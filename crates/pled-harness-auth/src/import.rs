//! Reuse of credentials another CLI already stored on this machine.
//!
//! Files written by other tools are read in place and never modified, moved or
//! rewritten. Only the fields Pled Harness needs are taken.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{AuthError, Result};
use crate::store::Account;

#[cfg(test)]
#[path = "import_tests.rs"]
mod import_tests;

const DEFAULT_API_SERVER_URL: &str = "https://server.codeium.com";
const ALLOWED_API_SERVER_HOSTS: [&str; 2] =
    ["server.codeium.com", "server.enterprise.windsurf.com"];

/// `~/.local/share/devin/credentials.toml`, as written by the official `devin` CLI.
#[derive(Debug, Deserialize)]
struct DevinCredentialsFile {
    /// The account credential. Named after the Windsurf lineage of that CLI.
    #[serde(default)]
    windsurf_api_key: Option<String>,
    #[serde(default)]
    api_server_url: Option<String>,
    #[serde(default)]
    devin_webapp_host: Option<String>,
    #[serde(default)]
    devin_api_url: Option<String>,
}

/// Candidate locations for the official Devin CLI `credentials.toml` file,
/// ordered from most specific to fallback.
pub fn devin_credentials_candidates() -> Vec<PathBuf> {
    let xdg = std::env::var_os("XDG_DATA_HOME");
    let home = dirs::home_dir();
    let appdata = std::env::var_os("APPDATA");
    devin_credentials_candidates_from(
        xdg.as_deref(),
        home.as_deref(),
        appdata.as_deref(),
        cfg!(target_os = "macos"),
        cfg!(target_os = "windows"),
    )
}

fn devin_credentials_candidates_from(
    xdg_data_home: Option<&OsStr>,
    home_dir: Option<&Path>,
    appdata: Option<&OsStr>,
    is_macos: bool,
    is_windows: bool,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    };

    if let Some(dir) = xdg_data_home.filter(|v| !v.is_empty()) {
        push_unique(PathBuf::from(dir).join("devin/credentials.toml"));
    }
    if let Some(home) = home_dir {
        push_unique(home.join(".local/share/devin/credentials.toml"));
    }
    if is_windows && let Some(dir) = appdata.filter(|v| !v.is_empty()) {
        push_unique(PathBuf::from(dir).join("devin/credentials.toml"));
    }
    if is_macos && let Some(home) = home_dir {
        push_unique(home.join("Library/Application Support/devin/credentials.toml"));
    }

    if candidates.is_empty() {
        candidates.push(PathBuf::from("devin/credentials.toml"));
    }

    candidates
}

/// Preferred location of the official Devin CLI credentials (first existing candidate,
/// or the primary candidate when none exist on disk).
pub fn devin_credentials_path() -> PathBuf {
    let candidates = devin_credentials_candidates();
    candidates
        .iter()
        .find(|p| p.exists())
        .cloned()
        .unwrap_or_else(|| {
            candidates
                .into_iter()
                .next()
                .unwrap_or_else(|| PathBuf::from("devin/credentials.toml"))
        })
}

/// Read the Devin CLI credentials if they exist in any candidate location.
///
/// Returns `Ok(None)` when no candidate file exists, and an error when an existing
/// file cannot be parsed or fails validation.
pub fn devin_account(label: &str) -> Result<Option<Account>> {
    for path in devin_credentials_candidates() {
        if let Some(account) = devin_account_from(&path, label)? {
            return Ok(Some(account));
        }
    }
    Ok(None)
}

/// Require and import Devin CLI credentials from candidate paths, failing with an
/// actionable message naming all probed paths if no file is found.
pub fn devin_cli_account(label: &str) -> Result<Account> {
    let candidates = devin_credentials_candidates();
    for path in &candidates {
        if let Some(account) = devin_account_from(path, label)? {
            return Ok(account);
        }
    }

    let probed = candidates
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(AuthError::Denied(format!(
        "No Devin CLI credentials found (probed: {probed}). Run `devin auth login`, then retry."
    )))
}

/// Read and validate a Devin CLI `credentials.toml` file at `path`.
pub fn devin_account_from(path: impl AsRef<Path>, label: &str) -> Result<Option<Account>> {
    let path = path.as_ref();
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(AuthError::Io)?;
    let parsed: DevinCredentialsFile = toml::from_str(&text).map_err(|e| {
        AuthError::Store(format!(
            "{} is not a readable devin credentials file: {e}",
            path.display()
        ))
    })?;

    let api_key = parsed
        .windsurf_api_key
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            AuthError::Denied(format!(
                "{} holds no api key; run `devin auth login` first",
                path.display()
            ))
        })?
        .to_string();

    let api_server_url = validate_api_server_url(path, parsed.api_server_url.as_deref())?;

    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".to_string(),
        serde_json::Value::String(api_server_url),
    );
    for (key, value) in [
        ("devin_webapp_host", parsed.devin_webapp_host),
        ("devin_api_url", parsed.devin_api_url),
    ] {
        if let Some(v) = value
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
        {
            extra.insert(key.to_string(), serde_json::Value::String(v));
        }
    }
    extra.insert(
        "imported_from".to_string(),
        serde_json::Value::String(path.display().to_string()),
    );
    // The official CLI mints a per-session token on top of the stored key; without a
    // captured login we reuse the key for both halves of the credential pair.
    extra.insert(
        "session_token".to_string(),
        serde_json::Value::String(api_key.clone()),
    );

    Ok(Some(Account {
        label: label.to_string(),
        kind: "oauth".to_string(),
        access: api_key,
        refresh: None,
        expires_at: None,
        email: None,
        extra,
    }))
}

fn validate_api_server_url(path: &Path, raw: Option<&str>) -> Result<String> {
    let Some(trimmed) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(DEFAULT_API_SERVER_URL.to_string());
    };

    let parsed = url::Url::parse(trimmed).map_err(|e| {
        AuthError::Store(format!(
            "{} has invalid api_server_url '{trimmed}': {e}",
            path.display()
        ))
    })?;

    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(AuthError::Store(format!(
            "{} has unsupported api_server_url scheme '{}'",
            path.display(),
            parsed.scheme()
        )));
    }

    let host = parsed.host_str().unwrap_or("");
    if !ALLOWED_API_SERVER_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return Err(AuthError::Store(format!(
            "{} has unsupported api_server_url host '{host}' (expected server.codeium.com or server.enterprise.windsurf.com)",
            path.display()
        )));
    }

    Ok(trimmed.to_string())
}
