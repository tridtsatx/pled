//! Shareable setup files (`pled-setup.toml`): one person exports the API keys of
//! their API-key providers plus a default model/effort and a few UI prefs, another
//! applies them with `pled setup <file|https-url>`.
//!
//! The file is declarative data only — nothing in it is ever executed. OAuth and
//! CLI sign-ins are personal and cannot be exported; MCP servers, hooks and anything
//! else that runs commands are out of scope by design. A file can be encrypted with
//! a passphrase (age, scrypt recipient, ASCII armor), so it stays a text file that
//! fits in a gist.
//!
//! - [`bundle`]: the format, strict parsing and validation, key masking.
//! - [`crypto`]: passphrase encryption.
//! - [`source`]: local path vs `https://` URL, capped reads and downloads.
//! - [`create`]: building a bundle from the local credential store and settings.
//! - [`apply`]: applying a bundle (keys through the daemon, defaults and UI prefs
//!   through the config/prefs write paths) and the human summaries.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod apply;
pub mod bundle;
pub mod create;
pub mod crypto;
pub mod source;

use std::path::PathBuf;

pub use apply::{
    ApplyChoices, ItemReport, Outcome, allowlist_conflict, apply, model_conflict, render_report,
};
pub use bundle::{
    Bundle, Defaults, DetectedSetup, MAX_BUNDLE_BYTES, ModelsPolicy, ProviderExtra, ProviderKey,
    SCHEMA_VERSION, UiPrefs, detect_setup_file, is_setup_file_candidate, mask_key, render_summary,
    render_summary_with_context, shareable_provider,
};
pub use create::{
    CreateOptions, DEFAULT_FILE_NAME, build_bundle, create_text, current_defaults, current_ui,
    export_custom_as_builtin, write_private,
};
pub use crypto::{MIN_PASSPHRASE_CHARS, decrypt, encrypt, is_encrypted};
pub use source::{Source, fetch, read_path};

/// Everything that can go wrong creating, loading or applying a setup file.
/// Messages never contain API keys or passphrases.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("setup file is larger than {max} bytes")]
    TooLarge { max: usize },
    #[error("setup file is not valid UTF-8 text")]
    NotUtf8,
    #[error("invalid setup file: {0}")]
    Invalid(String),
    #[error(
        "setup file version {found} is not supported (this Pled Harness reads version {SCHEMA_VERSION}); update Pled Harness"
    )]
    Version { found: i64 },
    #[error("refusing {0}: only https:// URLs are allowed")]
    InsecureUrl(String),
    #[error("unsupported URL scheme '{0}': pass a local file path or an https:// URL")]
    UnsupportedScheme(String),
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("download failed: {0}")]
    Download(String),
    #[error(
        "the URL returned a web page, not a Pled Harness setup file; use the raw file link (on a gist: the Raw button)"
    )]
    Html,
    #[error("wrong passphrase")]
    WrongPassphrase,
    #[error("the passphrase must be at least {MIN_PASSPHRASE_CHARS} characters")]
    WeakPassphrase,
    #[error("cannot decrypt the setup file: {0}")]
    Decrypt(String),
    #[error("cannot encrypt the setup file: {0}")]
    Encrypt(String),
    /// The local state cannot produce the requested bundle (no key stored, an OAuth
    /// account, an unknown provider).
    #[error("{0}")]
    Create(String),
}
