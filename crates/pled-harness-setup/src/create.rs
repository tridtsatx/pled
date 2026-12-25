//! Building a setup file from this machine's credential store and settings.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use pled_harness_auth::store::AuthStore;
use pled_harness_config::Paths;
use pled_harness_types::Config;

use crate::bundle::{
    Bundle, Defaults, ModelsPolicy, ProviderExtra, ProviderKey, SCHEMA_VERSION, UiPrefs,
    is_builtin_theme, shareable_provider,
};
use crate::{SetupError, crypto};

#[cfg(test)]
#[path = "create_tests.rs"]
mod create_tests;

/// `pled setup create` writes here unless `-o` says otherwise.
pub const DEFAULT_FILE_NAME: &str = "pled-setup.toml";

/// What to put in a new setup file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreateOptions {
    /// Catalog provider ids (or aliases) whose active credential is exported.
    pub providers: Vec<String>,
    /// Builtin provider id → the credential-store account exported under it: a custom
    /// provider that is that builtin under another name ([`export_custom_as_builtin`]).
    pub accounts: BTreeMap<String, String>,
    pub defaults: Option<Defaults>,
    pub models: Option<ModelsPolicy>,
    pub ui: Option<UiPrefs>,
}

/// The bundle for `opts`, credentials taken from each provider's active account in
/// `store`. API-key accounts and `devin` (explicit OAuth exception) qualify; other
/// OAuth/CLI sign-ins are refused with a reason.
pub fn build_bundle(store: &AuthStore, opts: &CreateOptions) -> Result<Bundle, SetupError> {
    let mut providers = Vec::with_capacity(opts.providers.len());
    for id in &opts.providers {
        let Some(desc) = shareable_provider(id) else {
            return Err(SetupError::Create(format!(
                "'{id}' is not an API-key provider; OAuth and CLI sign-ins (other than devin) are personal and cannot be shared"
            )));
        };
        if desc.id == "devin" {
            let Some(account) = store.get("devin") else {
                return Err(SetupError::Create(
                    "no Devin account stored (sign in in Settings → Providers or with /login devin)"
                        .to_owned(),
                ));
            };
            let extra_str = |key: &str| {
                account
                    .extra
                    .get(key)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            let extra = ProviderExtra {
                api_server_url: extra_str("api_server_url"),
                devin_webapp_host: extra_str("devin_webapp_host"),
                devin_api_url: extra_str("devin_api_url"),
            };
            providers.push(ProviderKey {
                id: "devin".to_owned(),
                api_key: account.access.clone(),
                extra: (!extra.is_empty()).then_some(extra),
            });
            continue;
        }
        let account_id = opts.accounts.get(desc.id).map_or(desc.id, String::as_str);
        let Some(account) = store.get(account_id) else {
            return Err(SetupError::Create(format!(
                "no API key stored for {} (add one in Settings → Providers or with /login {})",
                desc.display_name, desc.id
            )));
        };
        if account.kind != "api_key" {
            return Err(SetupError::Create(format!(
                "the active {} account is a '{}' sign-in, not an API key; only API keys can be shared",
                desc.display_name, account.kind
            )));
        }
        providers.push(ProviderKey {
            id: desc.id.to_owned(),
            api_key: account.access.clone(),
            extra: None,
        });
    }
    let mut bundle = Bundle {
        version: SCHEMA_VERSION,
        providers,
        defaults: opts.defaults.clone().filter(|d| !d.is_empty()),
        models: opts.models.clone().filter(|m| !m.is_empty()),
        ui: opts.ui.clone().filter(|u| !u.is_empty()),
    };
    bundle.validate()?;
    Ok(bundle)
}

/// Lets `opts` export custom providers of `config` that are a builtin under another name: a
/// custom provider that is not shareable itself, whose `base_url` is served by a shareable
/// builtin (`builtin_for` maps a base URL to that builtin's id), goes into the file as the
/// builtin, with the custom provider's credential; `provider/model` routes in the defaults and
/// the allow-list follow. Returns the renames, custom id → builtin id.
pub fn export_custom_as_builtin(
    opts: &mut CreateOptions,
    config: &Config,
    builtin_for: impl Fn(&str) -> Option<&'static str>,
) -> BTreeMap<String, String> {
    let mut renames = BTreeMap::new();
    for id in &mut opts.providers {
        if shareable_provider(id).is_some() {
            continue;
        }
        let Some(builtin) = config
            .providers
            .get(id.as_str())
            .and_then(|custom| builtin_for(&custom.base_url))
            .filter(|builtin| shareable_provider(builtin).is_some())
        else {
            continue;
        };
        opts.accounts.insert(builtin.to_owned(), id.clone());
        renames.insert(
            std::mem::replace(id, builtin.to_owned()),
            builtin.to_owned(),
        );
    }
    let rename = |route: &mut String| {
        if let Some((provider, model)) = route.split_once('/')
            && let Some(builtin) = renames.get(provider)
        {
            *route = format!("{builtin}/{model}");
        }
    };
    if let Some(model) = opts.defaults.as_mut().and_then(|d| d.model.as_mut()) {
        rename(model);
    }
    if let Some(policy) = &mut opts.models {
        policy.allowed.iter_mut().for_each(rename);
    }
    renames
}

/// The finished file text for `opts`, encrypted when `passphrase` is given.
/// Blocking: reads `auth.json`, and scrypt takes a moment — run it off a UI thread.
pub fn create_text(
    paths: &Paths,
    opts: &CreateOptions,
    passphrase: Option<&str>,
) -> Result<String, SetupError> {
    let store = AuthStore::load_from(paths.auth_file())
        .map_err(|e| SetupError::Create(format!("cannot read the credential store: {e}")))?;
    let text = build_bundle(&store, opts)?.to_toml()?;
    match passphrase {
        Some(passphrase) => crypto::encrypt(&text, passphrase),
        None => Ok(text),
    }
}

/// The receiver's (or sender's) default route and effort: the remembered choice in
/// `prefs.toml`, else `[provider]` in the config.
pub fn current_defaults(paths: &Paths, config: &Config) -> Defaults {
    let prefs = pled_harness_config::load_prefs(paths);
    Defaults {
        model: prefs.model.or_else(|| config.provider.default.clone()),
        effort: prefs.effort.or(config.provider.effort),
    }
}

/// The shareable UI settings of `config`; a user-defined theme is left out because
/// its file would not exist on the other machine.
pub fn current_ui(config: &Config) -> UiPrefs {
    let theme = config.gui.theme_name();
    UiPrefs {
        theme: is_builtin_theme(theme).then(|| theme.to_owned()),
        show_thinking: Some(config.ui.show_thinking),
        beginner_mode: config.ui.beginner_mode.then_some(true),
    }
}

/// Write `text` readable by the owner only (0600). Without `overwrite` an existing
/// file is an error rather than silently replaced.
pub fn write_private(path: &Path, text: &str, overwrite: bool) -> Result<(), SetupError> {
    let write_err = |source| SetupError::Write {
        path: path.to_path_buf(),
        source,
    };
    let mut options = pled_harness_sys::private_open_options();
    if overwrite {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(write_err)?;
    // The creation mode applies only to a new file; an overwritten file keeps its old bits.
    pled_harness_sys::restrict_file(&file).map_err(write_err)?;
    file.write_all(text.as_bytes()).map_err(write_err)
}
