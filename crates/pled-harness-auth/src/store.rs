//! Persistent credential store for OAuth tokens and API keys.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::{AuthError, Result};

/// Provider key prefix for MCP server OAuth credentials stored in `auth.json`.
pub const MCP_KEY_PREFIX: &str = "mcp:";

/// Return the [`AuthStore`] provider key for an MCP server (`mcp:<server>`).
pub fn mcp_provider_key(server: &str) -> String {
    format!("{MCP_KEY_PREFIX}{server}")
}

/// Stored credential for a single account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// Account label or identifier (e.g. `"openai-1"`).
    pub label: String,
    /// Credential kind (e.g. `"oauth"`, `"api_key"`).
    pub kind: String,
    /// Access token or secret key.
    pub access: String,
    /// Optional OAuth refresh token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    /// Token expiry timestamp in unix epoch seconds or milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Associated user email address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Provider-specific metadata (e.g. Devin's API URLs, org_id).
    #[serde(default)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Provider entry holding multiple accounts and the active account label.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProviderEntry {
    /// Currently active account label for this provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// List of configured accounts for this provider.
    #[serde(default)]
    pub accounts: Vec<Account>,
}

/// Root data model for `auth.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuthStoreData {
    /// Schema format version (default: 1).
    pub version: u32,
    /// Per-provider account collections.
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderEntry>,
}

impl Default for AuthStoreData {
    fn default() -> Self {
        Self {
            version: 1,
            providers: BTreeMap::new(),
        }
    }
}

/// Atomic filesystem credential store.
#[derive(Clone, Debug)]
pub struct AuthStore {
    path: PathBuf,
    data: AuthStoreData,
}

impl AuthStore {
    /// Load the credential store from the default discovery location:
    /// `Paths::discover().auth_file()` (`~/.pled/state/auth.json`).
    ///
    /// If the file does not exist, returns an empty store without error.
    /// If the file exists but is corrupted, returns [`AuthError::Store`].
    pub fn load() -> Result<Self> {
        let paths = pled_harness_config::Paths::discover();
        Self::load_from(paths.auth_file())
    }

    /// Load the credential store from a specific path.
    pub fn load_from(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Ok(Self {
                path,
                data: AuthStoreData::default(),
            });
        }

        let content = std::fs::read_to_string(&path).map_err(|e| {
            AuthError::Store(format!(
                "failed to read auth file at {}: {e}",
                path.display()
            ))
        })?;

        let data: AuthStoreData = serde_json::from_str(&content).map_err(|e| {
            AuthError::Store(format!("corrupt auth file at {}: {e}", path.display()))
        })?;

        Ok(Self { path, data })
    }

    /// Create an empty in-memory store configured to save to `path`.
    pub fn new_empty(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            data: AuthStoreData::default(),
        }
    }

    /// Return the file path associated with this store.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Save the credential store atomically to its configured path.
    ///
    /// Creates parent directories with mode `0700` on Unix.
    /// Writes to a temporary file in the same directory, owner-only (`0600` on Unix),
    /// and atomically renames the temporary file over the target path.
    pub fn save(&self) -> Result<()> {
        self.save_to(&self.path)
    }

    /// Save the credential store atomically to the specified path.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let dir = path.parent().unwrap_or_else(|| Path::new("."));

        // Ensure the directory exists and is owner-only.
        pled_harness_sys::create_private_dir(dir).map_err(AuthError::Io)?;
        let _ = pled_harness_sys::restrict_dir(dir);

        let rand_suffix: u64 = rand::random();
        let file_stem = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("auth.json");
        let temp_path = dir.join(format!(".{file_stem}.{rand_suffix}.tmp"));

        let serialized = serde_json::to_string_pretty(&self.data)?;

        // Write content to an owner-only temporary file (0600 on Unix from the first byte)
        let written = pled_harness_sys::open_private(&temp_path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, serialized.as_bytes()));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&temp_path);
            return Err(AuthError::Io(err));
        }

        // Atomic rename
        if let Err(err) = std::fs::rename(&temp_path, path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(AuthError::Io(err));
        }

        Ok(())
    }

    /// Return the active account for `provider`, if one is set.
    pub fn get(&self, provider: &str) -> Option<&Account> {
        let entry = self.data.providers.get(provider)?;
        let active_label = entry.active.as_deref()?;
        entry.accounts.iter().find(|acc| acc.label == active_label)
    }

    /// Return all configured accounts for `provider`.
    pub fn accounts(&self, provider: &str) -> &[Account] {
        self.data
            .providers
            .get(provider)
            .map(|e| e.accounts.as_slice())
            .unwrap_or(&[])
    }

    /// Every stored account of every provider, as `(provider, account)`.
    pub fn all_accounts(&self) -> impl Iterator<Item = (&str, &Account)> {
        self.data.providers.iter().flat_map(|(provider, entry)| {
            entry
                .accounts
                .iter()
                .map(move |account| (provider.as_str(), account))
        })
    }

    /// Return the active account label for `provider`.
    pub fn active_label(&self, provider: &str) -> Option<&str> {
        self.data
            .providers
            .get(provider)
            .and_then(|e| e.active.as_deref())
    }

    /// Insert or update an account for `provider`.
    ///
    /// If an account with the same label already exists, it is replaced in place.
    /// If no active account is currently set for `provider`, this account becomes active.
    pub fn upsert(&mut self, provider: &str, account: Account) {
        let entry = self.data.providers.entry(provider.to_string()).or_default();
        if entry.active.is_none() {
            entry.active = Some(account.label.clone());
        }

        if let Some(pos) = entry.accounts.iter().position(|a| a.label == account.label) {
            entry.accounts[pos] = account;
        } else {
            entry.accounts.push(account);
        }
    }

    /// Label under which `key` joins `provider`'s accounts without replacing any:
    /// the label of an API-key account already holding exactly this key, else the
    /// first free one of `base`, `base-2`, `base-3`, …
    pub fn label_for_new_api_key(&self, provider: &str, base: &str, key: &str) -> String {
        let accounts = self.accounts(provider);
        if let Some(same) = accounts
            .iter()
            .find(|a| a.kind == "api_key" && a.access == key)
        {
            return same.label.clone();
        }
        let taken = |label: &str| accounts.iter().any(|a| a.label == label);
        if !taken(base) {
            return base.to_string();
        }
        let mut n = 2u32;
        loop {
            let label = format!("{base}-{n}");
            if !taken(&label) {
                return label;
            }
            n += 1;
        }
    }

    /// Label under which an OAuth/session-token credential (such as Devin) joins
    /// `provider`'s accounts without replacing any: the label of an account of
    /// `kind` already holding exactly `access`, else the first free
    /// `<prefix>-1`, `<prefix>-2`, …
    pub fn label_for_new_numbered(
        &self,
        provider: &str,
        prefix: &str,
        kind: &str,
        access: &str,
    ) -> String {
        let accounts = self.accounts(provider);
        if let Some(same) = accounts
            .iter()
            .find(|a| a.kind == kind && a.access == access)
        {
            return same.label.clone();
        }
        let taken = |label: &str| accounts.iter().any(|a| a.label == label);
        let mut n = 1u32;
        loop {
            let label = format!("{prefix}-{n}");
            if !taken(&label) {
                return label;
            }
            n += 1;
        }
    }

    /// Remove the account with `label` from `provider`.
    ///
    /// If the removed account was active, activates the first remaining account,
    /// or clears the active label if none remain. Returns `true` if an account was removed.
    pub fn remove(&mut self, provider: &str, label: &str) -> bool {
        let Some(entry) = self.data.providers.get_mut(provider) else {
            return false;
        };

        let initial_len = entry.accounts.len();
        entry.accounts.retain(|a| a.label != label);
        let removed = entry.accounts.len() < initial_len;

        if removed && entry.active.as_deref() == Some(label) {
            entry.active = entry.accounts.first().map(|a| a.label.clone());
        }

        removed
    }

    /// Remove every account stored under `provider`.
    ///
    /// Returns `true` if the provider entry existed and was removed.
    pub fn remove_provider(&mut self, provider: &str) -> bool {
        self.data.providers.remove(provider).is_some()
    }

    /// Set the active account label for `provider`.
    ///
    /// Fails with [`AuthError::Store`] if the account label is not found.
    pub fn set_active(&mut self, provider: &str, label: &str) -> Result<()> {
        let entry = self.data.providers.get_mut(provider).ok_or_else(|| {
            AuthError::UnknownProvider(format!("provider '{provider}' not found in store"))
        })?;

        if !entry.accounts.iter().any(|a| a.label == label) {
            return Err(AuthError::Store(format!(
                "account '{label}' not found for provider '{provider}'"
            )));
        }

        entry.active = Some(label.to_string());
        Ok(())
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
