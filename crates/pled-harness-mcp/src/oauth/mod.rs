//! OAuth 2.0 client support for HTTP MCP servers.
//!
//! Implements:
//! - RFC 9728 Protected Resource Metadata discovery (`WWW-Authenticate` hint + well-known)
//! - RFC 8414 Authorization Server Metadata discovery (+ OpenID Connect fallback)
//! - RFC 7591 Dynamic Client Registration (when `client_id` is not configured)
//! - Authorization Code + PKCE (S256) login via loopback [`pled_harness_auth::CallbackListener`]
//! - Persistent storage in [`pled_harness_auth::AuthStore`] under `mcp:<server>`
//! - Coordinated single-flight token refresh on HTTP `401 Unauthorized`

mod discovery;
mod login;
mod manager;
mod tokens;
mod url;

use std::time::Duration;

pub use discovery::{
    AuthorizationServerMetadata, ClientRegistrationResponse, ProtectedResourceMetadata,
    ResolvedOAuthEndpoints, discover_authorization_server, discover_protected_resource,
    register_dynamic_client, resolve_oauth_config,
};
pub use manager::{BrowserOpener, McpOAuthManager};
pub use pled_harness_auth::Progress as OAuthProgress;
pub use tokens::{
    REFRESH_WINDOW_SECS, StoredOAuthMeta, StoredOAuthToken, TokenResponse, account_from_token,
    exchange_authorization_code, is_terminal_refresh_error, refresh_access_token,
    token_from_account, token_needs_refresh,
};
pub use url::{
    WwwAuthenticateChallenge, authorization_server_well_known_urls, default_resource_url,
    parse_www_authenticate, protected_resource_well_known_urls, urlencode, validate_oauth_url,
};

/// Default loopback callback path registered for MCP OAuth redirects.
pub const DEFAULT_CALLBACK_PATH: &str = "/oauth/callback";
/// Default timeout waiting for the browser OAuth callback.
pub const DEFAULT_LOGIN_TIMEOUT: Duration = Duration::from_secs(180);
/// Default timeout for discovery, registration, and token HTTP exchanges.
pub const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// Default account label under `mcp:<server>` in `AuthStore`.
pub const DEFAULT_ACCOUNT_LABEL: &str = "default";
