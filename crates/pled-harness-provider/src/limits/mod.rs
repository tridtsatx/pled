//! Subscription usage windows (5-hour, weekly, monthly quotas) of providers
//! that report them, mapped onto the wire's [`pled_harness_types::RateWindowInfo`]:
//!
//! - ChatGPT/Codex sends `x-codex-primary-*` / `x-codex-secondary-*` headers on
//!   every Responses API reply ([`codex`]);
//! - the saved usage resets of a ChatGPT plan have their own routes and are not
//!   windows ([`codex_resets`]);
//! - OpenCode Go answers `GET {base}/v1/usage` with its rolling 5-hour, weekly
//!   and monthly windows ([`opencode_go`]);
//! - the coding plans of Z.AI / Zhipu ([`zai`]), Kimi ([`kimi`]) and MiniMax
//!   ([`minimax`]) have a quota endpoint each;
//! - Synthetic answers `GET /v2/quotas` with its rolling 5-hour requests and weekly
//!   credits ([`synthetic`]).
//!
//! Which fetcher a provider uses is its [`QuotaKind`] (a field of the builtin
//! table, [`kind_of`]); a plan without a documented endpoint has none and no card.
//! Claude Code's windows arrive through its loop transport, not here.

use pled_harness_types::RateWindowInfo;

use crate::ProviderError;

pub mod codex;
pub mod codex_resets;
mod http;
pub mod kimi;
pub mod minimax;
pub mod opencode_go;
pub mod synthetic;
pub mod zai;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod mod_tests;

/// Which usage endpoint a provider's subscription is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaKind {
    OpencodeGo,
    Zai,
    Kimi,
    Minimax,
    Synthetic,
}

impl QuotaKind {
    /// The usage URL for a provider at `base_url`; `None` when that base is not
    /// one the endpoint serves.
    pub fn usage_url(self, base_url: &str) -> Option<String> {
        match self {
            Self::OpencodeGo => opencode_go::usage_url(base_url).map(String::from),
            Self::Zai => zai::usage_url(base_url),
            Self::Kimi => Some(kimi::usage_url(base_url)),
            Self::Minimax => minimax::usage_url(base_url),
            Self::Synthetic => synthetic::usage_url(base_url),
        }
    }

    /// Reads the windows of the provider at `base_url` with its `api_key`;
    /// `Ok(None)` when the base has no usage endpoint.
    pub async fn fetch(
        self,
        client: &reqwest::Client,
        base_url: &str,
        api_key: &str,
    ) -> Result<Option<Vec<RateWindowInfo>>, ProviderError> {
        let Some(url) = self.usage_url(base_url) else {
            return Ok(None);
        };
        let windows = match self {
            Self::OpencodeGo => opencode_go::fetch(client, &url, api_key).await,
            Self::Zai => zai::fetch(client, &url, api_key).await,
            Self::Kimi => kimi::fetch(client, &url, api_key).await,
            Self::Minimax => minimax::fetch(client, &url, api_key).await,
            Self::Synthetic => synthetic::fetch(client, &url, api_key).await,
        }?;
        Ok(Some(windows))
    }
}

/// The usage endpoint of provider `id` at `base_url`: its builtin entry's
/// [`QuotaKind`], else OpenCode Go when the base is its own (a custom entry
/// pointed at it).
pub fn kind_of(id: &str, base_url: &str) -> Option<QuotaKind> {
    crate::builtin::find_builtin(id)
        .and_then(|b| b.quota)
        .or_else(|| opencode_go::usage_url(base_url).map(|_| QuotaKind::OpencodeGo))
}

/// Label of a window of `minutes`: `5h`, `7d`, `30d`, `90m`.
pub(crate) fn window_label(minutes: i64) -> Option<String> {
    const HOUR: i64 = 60;
    const DAY: i64 = 24 * HOUR;
    match minutes {
        m if m <= 0 => None,
        m if m % DAY == 0 => Some(format!("{}d", m / DAY)),
        m if m % HOUR == 0 => Some(format!("{}h", m / HOUR)),
        m => Some(format!("{m}m")),
    }
}
