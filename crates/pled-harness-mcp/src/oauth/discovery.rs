//! RFC 9728 / RFC 8414 (+ OIDC) metadata discovery and RFC 7591 dynamic client registration.

use std::time::Duration;

use pled_harness_net::{MAX_ERROR_BODY_BYTES, MAX_JSON_BODY_BYTES};
use pled_harness_types::McpOAuthConfig;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};

use super::url::{
    authorization_server_well_known_urls, canonical_origin, default_resource_url,
    protected_resource_well_known_urls, validate_oauth_url,
};

/// RFC 9728 OAuth 2.0 Protected Resource Metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedResourceMetadata {
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default)]
    pub authorization_servers: Vec<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
    #[serde(default)]
    pub bearer_methods_supported: Vec<String>,
}

/// RFC 8414 OAuth 2.0 Authorization Server Metadata (also compatible with OIDC Discovery).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationServerMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
    #[serde(default)]
    pub response_types_supported: Vec<String>,
    #[serde(default)]
    pub grant_types_supported: Vec<String>,
    #[serde(default)]
    pub code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
}

/// RFC 7591 Dynamic Client Registration request body.
#[derive(Clone, Debug, Serialize)]
struct ClientRegistrationRequest<'a> {
    client_name: &'a str,
    redirect_uris: Vec<&'a str>,
    grant_types: Vec<&'a str>,
    response_types: Vec<&'a str>,
    token_endpoint_auth_method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
}

/// RFC 7591 Dynamic Client Registration response body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientRegistrationResponse {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub token_endpoint_auth_method: Option<String>,
}

/// Resolved OAuth endpoints and parameters ready for authorization + PKCE.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedOAuthEndpoints {
    pub authorization_url: String,
    pub token_url: String,
    pub registration_url: Option<String>,
    pub issuer: Option<String>,
    pub resource: Option<String>,
    pub resource_metadata: Option<String>,
    pub scopes: Vec<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub token_endpoint_auth_method: Option<String>,
}

/// Fetch and deserialize JSON from `url` with strict byte and time bounds.
async fn fetch_json_bounded<T: for<'de> Deserialize<'de>>(
    client: &Client,
    url: &str,
    timeout: Duration,
) -> Result<(Option<StatusCode>, T), (Option<StatusCode>, String)> {
    let mut resp = tokio::time::timeout(timeout, client.get(url).send())
        .await
        .map_err(|_| {
            (
                None,
                format!("request to '{url}' timed out after {timeout:?}"),
            )
        })?
        .map_err(|e| (None, format!("request to '{url}' failed: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        let excerpt = pled_harness_net::read_error_text_with_timeout(
            &mut resp,
            MAX_ERROR_BODY_BYTES,
            timeout,
        )
        .await;
        return Err((
            Some(status),
            format!("GET '{url}' returned HTTP {status}: {excerpt}"),
        ));
    }

    let bytes =
        pled_harness_net::read_body_capped_with_timeout(&mut resp, MAX_JSON_BODY_BYTES, timeout)
            .await
            .map_err(|e| (Some(status), format!("failed reading '{url}': {e}")))?;

    let parsed = serde_json::from_slice::<T>(&bytes)
        .map_err(|e| (Some(status), format!("invalid JSON from '{url}': {e}")))?;
    Ok((Some(status), parsed))
}

/// Discover RFC 9728 Protected Resource Metadata using an optional `WWW-Authenticate` hint.
///
/// Returns `Ok(None)` when well-known endpoints return 404/405 so callers may fall back to
/// probing the server origin as an RFC 8414 authorization server.
pub async fn discover_protected_resource(
    client: &Client,
    server_url: &Url,
    hint_url: Option<&str>,
    timeout: Duration,
) -> Result<Option<(String, ProtectedResourceMetadata)>, String> {
    let candidates = match hint_url.filter(|s| !s.trim().is_empty()) {
        Some(hint) => {
            let validated = validate_oauth_url(hint)?;
            vec![validated.to_string()]
        }
        None => protected_resource_well_known_urls(server_url),
    };

    let mut last_err = None;
    for candidate in candidates {
        let validated = validate_oauth_url(&candidate)?;
        match fetch_json_bounded::<ProtectedResourceMetadata>(client, validated.as_str(), timeout)
            .await
        {
            Ok((_, meta)) => return Ok(Some((validated.to_string(), meta))),
            Err((Some(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED), _)) => continue,
            Err((_, msg)) => last_err = Some(msg),
        }
    }

    if let Some(err) = last_err {
        return Err(err);
    }
    Ok(None)
}

/// Discover RFC 8414 Authorization Server Metadata (with OIDC Discovery 1.0 fallback).
pub async fn discover_authorization_server(
    client: &Client,
    issuer_url: &str,
    timeout: Duration,
) -> Result<AuthorizationServerMetadata, String> {
    let issuer = validate_oauth_url(issuer_url)?;
    let candidates = authorization_server_well_known_urls(&issuer);
    let expected_issuer = issuer.as_str().trim_end_matches('/');

    let mut last_err = None;
    for candidate in candidates {
        match fetch_json_bounded::<AuthorizationServerMetadata>(client, &candidate, timeout).await {
            Ok((_, meta)) => {
                let actual_issuer = meta.issuer.trim_end_matches('/');
                if actual_issuer != expected_issuer {
                    return Err(format!(
                        "authorization server issuer mismatch: expected '{expected_issuer}', got '{actual_issuer}'"
                    ));
                }
                validate_oauth_url(&meta.authorization_endpoint)?;
                validate_oauth_url(&meta.token_endpoint)?;
                if let Some(reg) = meta.registration_endpoint.as_deref() {
                    validate_oauth_url(reg)?;
                }
                if !meta.code_challenge_methods_supported.is_empty()
                    && !meta
                        .code_challenge_methods_supported
                        .iter()
                        .any(|m| m.eq_ignore_ascii_case("S256"))
                {
                    return Err(format!(
                        "authorization server '{expected_issuer}' does not advertise PKCE S256 support"
                    ));
                }
                return Ok(meta);
            }
            Err((Some(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED), _)) => continue,
            Err((_, msg)) => last_err = Some(msg),
        }
    }

    Err(last_err.unwrap_or_else(|| {
        format!("authorization server metadata not found for issuer '{expected_issuer}'")
    }))
}

/// Perform RFC 7591 Dynamic Client Registration for a public PKCE client.
pub async fn register_dynamic_client(
    client: &Client,
    registration_url: &str,
    redirect_uri: &str,
    scopes: &[String],
    timeout: Duration,
) -> Result<ClientRegistrationResponse, String> {
    let validated = validate_oauth_url(registration_url)?;
    let scope = if scopes.is_empty() {
        None
    } else {
        Some(scopes.join(" "))
    };
    let req_body = ClientRegistrationRequest {
        client_name: "Pled Harness",
        redirect_uris: vec![redirect_uri],
        grant_types: vec!["authorization_code", "refresh_token"],
        response_types: vec!["code"],
        token_endpoint_auth_method: "none",
        scope,
    };

    let mut resp = tokio::time::timeout(
        timeout,
        client.post(validated.as_str()).json(&req_body).send(),
    )
    .await
    .map_err(|_| {
        format!("dynamic client registration at '{validated}' timed out after {timeout:?}")
    })?
    .map_err(|e| format!("dynamic client registration at '{validated}' failed: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        let excerpt = pled_harness_net::read_error_text_with_timeout(
            &mut resp,
            MAX_ERROR_BODY_BYTES,
            timeout,
        )
        .await;
        return Err(format!(
            "dynamic client registration failed (HTTP {status}): {excerpt}"
        ));
    }

    let bytes =
        pled_harness_net::read_body_capped_with_timeout(&mut resp, MAX_JSON_BODY_BYTES, timeout)
            .await
            .map_err(|e| format!("failed reading dynamic registration response: {e}"))?;

    let parsed: ClientRegistrationResponse = serde_json::from_slice(&bytes)
        .map_err(|e| format!("invalid dynamic registration JSON: {e}"))?;
    if parsed.client_id.trim().is_empty() {
        return Err("dynamic client registration returned empty client_id".to_string());
    }
    Ok(parsed)
}

/// Resolve OAuth endpoints by combining explicit [`McpOAuthConfig`], `WWW-Authenticate`
/// hints, RFC 9728 Protected Resource Metadata, and RFC 8414 Authorization Server Metadata.
pub async fn resolve_oauth_config(
    client: &Client,
    server_url: &Url,
    explicit_cfg: Option<&McpOAuthConfig>,
    challenge_hint: Option<&str>,
    challenge_scope: Option<&str>,
    timeout: Duration,
) -> Result<ResolvedOAuthEndpoints, String> {
    let explicit_auth = explicit_cfg
        .and_then(|c| c.authorization_url.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let explicit_token = explicit_cfg
        .and_then(|c| c.token_url.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let explicit_scopes: Vec<String> = explicit_cfg.map(|c| c.scopes.clone()).unwrap_or_default();
    let explicit_client_id = explicit_cfg
        .and_then(|c| c.client_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let explicit_client_secret = explicit_cfg
        .and_then(|c| c.client_secret.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let parsed_challenge_scopes = parse_scope_list(challenge_scope);

    if let (Some(auth_url), Some(token_url)) = (explicit_auth, explicit_token) {
        let auth_url = validate_oauth_url(auth_url)?.to_string();
        let token_url = validate_oauth_url(token_url)?.to_string();
        let scopes = if !explicit_scopes.is_empty() {
            explicit_scopes
        } else {
            parsed_challenge_scopes
        };
        return Ok(ResolvedOAuthEndpoints {
            authorization_url: auth_url,
            token_url,
            registration_url: None,
            issuer: None,
            resource: None,
            resource_metadata: challenge_hint.map(str::to_string),
            scopes,
            client_id: explicit_client_id,
            client_secret: explicit_client_secret,
            token_endpoint_auth_method: None,
        });
    }

    let prm = discover_protected_resource(client, server_url, challenge_hint, timeout).await?;
    let (resource_metadata, resource, issuer_candidate, prm_scopes) = match prm {
        Some((meta_url, meta)) => {
            let issuer = meta
                .authorization_servers
                .into_iter()
                .find(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    format!(
                        "protected resource metadata at '{meta_url}' did not list any authorization_servers"
                    )
                })?;
            let resource = meta
                .resource
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| default_resource_url(server_url));
            (
                Some(meta_url),
                Some(resource),
                issuer,
                meta.scopes_supported,
            )
        }
        None => (None, None, canonical_origin(server_url), Vec::new()),
    };

    let as_meta = discover_authorization_server(client, &issuer_candidate, timeout).await?;
    let authorization_url = match explicit_auth {
        Some(url) => validate_oauth_url(url)?.to_string(),
        None => as_meta.authorization_endpoint,
    };
    let token_url = match explicit_token {
        Some(url) => validate_oauth_url(url)?.to_string(),
        None => as_meta.token_endpoint,
    };
    let scopes = if !explicit_scopes.is_empty() {
        explicit_scopes
    } else if !parsed_challenge_scopes.is_empty() {
        parsed_challenge_scopes
    } else if !prm_scopes.is_empty() {
        prm_scopes
    } else {
        as_meta.scopes_supported
    };

    Ok(ResolvedOAuthEndpoints {
        authorization_url,
        token_url,
        registration_url: as_meta.registration_endpoint,
        issuer: Some(as_meta.issuer),
        resource,
        resource_metadata,
        scopes,
        client_id: explicit_client_id,
        client_secret: explicit_client_secret,
        token_endpoint_auth_method: None,
    })
}

fn parse_scope_list(scope: Option<&str>) -> Vec<String> {
    scope
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod discovery_tests;
