//! Localized, non-secret validation errors shared by settings and onboarding.

use std::fmt;

use pled_harness_i18n::{Arg, key, tr_args};
use pled_harness_types::protocol::PROVIDER_MAX_CHARS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderFormError {
    EmptyKey,
    MultilineKey,
    MissingId,
    LongId,
    InvalidId,
    ReservedId,
    ChangedId,
    MissingUrl,
    UrlScheme,
    UrlHost,
}

impl ProviderFormError {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::EmptyKey => key!("settings-provider-error-empty-key"),
            Self::MultilineKey => key!("settings-provider-error-multiline-key"),
            Self::MissingId => key!("settings-provider-error-missing-id"),
            Self::LongId => key!("settings-provider-error-long-id"),
            Self::InvalidId => key!("settings-provider-error-invalid-id"),
            Self::ReservedId => key!("settings-provider-error-reserved-id"),
            Self::ChangedId => key!("settings-provider-error-changed-id"),
            Self::MissingUrl => key!("settings-provider-error-missing-url"),
            Self::UrlScheme => key!("settings-provider-error-url-scheme"),
            Self::UrlHost => key!("settings-provider-error-url-host"),
        }
    }
}

impl fmt::Display for ProviderFormError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&tr_args(
            self.key(),
            &[("max", Arg::from(PROVIDER_MAX_CHARS))],
        ))
    }
}

impl std::error::Error for ProviderFormError {}
