//! Daily discount windows providers run on a model, and the public pages that
//! state them. The table is what shipped with this build; a page that parses
//! (see [`crate::promo`]) replaces it for the providers it covers, so a promo
//! that ends or changes is followed without a release.
//!
//! Qwen Cloud (docs.qwencloud.com, Token Plan Individual overview, read
//! 2026-12-09): "Between 22:00 and 08:00 (UTC+8), qwen3.8-max and qwen3.8-flash
//! enjoy 60% off, and deepseek-v4-pro-0813, deepseek-v4-flash-0731,
//! deepseek-v4.1-flash, and deepseek-v4.1-flash-1017 enjoy 50% off." The Team
//! edition lists only the 50% DeepSeek models; the table follows the Individual
//! edition, the page the fetch reads too.
//!
//! The console shows these as a "40% Off Nights" badge on `qwen3.8-max` and
//! `auto`; no public page states that figure or any discount for `auto`, so
//! neither is in the table. The docs' own 60% is the number used.
//!
//! DeepSeek's own API does document an off-peak half price (api-docs.deepseek.com,
//! Models & Pricing note 2), but it is weekdays-only around Chinese holidays
//! (peak 01:00-04:00 and 06:00-10:00 UTC Monday to Friday, everything else off-peak)
//! — not a daily window, which is all [`Promo`] states. It is left out rather than
//! shown wrong.

use pled_harness_types::Promo;

/// One model's window, for every provider id in `providers`.
pub(crate) struct BuiltinPromo {
    pub providers: &'static [&'static str],
    pub models: &'static [&'static str],
    pub percent: u8,
    pub from_min: u16,
    pub to_min: u16,
    /// Minutes east of UTC of the zone the window is stated in.
    pub utc_offset_min: i16,
    pub note: &'static str,
}

/// A public page that states promo windows for some providers.
pub(crate) struct PromoSource {
    pub url: &'static str,
    /// The providers whose windows the page decides.
    pub providers: &'static [&'static str],
    /// The zone the page's times are in when it does not name one: the
    /// provider's home zone. Qwen Cloud's pages say `UTC+8`; the China docs
    /// say "every night" and are Beijing time (no DST there).
    pub default_utc_offset_min: i16,
    /// Text a page that is the one we mean always has. A page without it is
    /// not understood (a login wall, a redesign), so its silence on promos
    /// means nothing and the table stays.
    pub anchor: &'static str,
}

const QWEN_PROVIDERS: &[&str] = &["alibaba-token-plan", "alibaba-token-plan-cn"];
const QWEN_NOTE: &str =
    "Qwen Token Plan (Individual): discounted Credits every night, 22:00-08:00 UTC+8.";

pub(crate) static BUILTIN: &[BuiltinPromo] = &[
    BuiltinPromo {
        providers: QWEN_PROVIDERS,
        models: &["qwen3.8-max", "qwen3.8-flash"],
        percent: 60,
        from_min: 22 * 60,
        to_min: 8 * 60,
        utc_offset_min: 8 * 60,
        note: QWEN_NOTE,
    },
    BuiltinPromo {
        providers: QWEN_PROVIDERS,
        models: &[
            "deepseek-v4-pro-0813",
            "deepseek-v4-flash-0731",
            "deepseek-v4.1-flash",
            "deepseek-v4.1-flash-1017",
        ],
        percent: 50,
        from_min: 22 * 60,
        to_min: 8 * 60,
        utc_offset_min: 8 * 60,
        note: QWEN_NOTE,
    },
];

pub(crate) static SOURCES: &[PromoSource] = &[
    PromoSource {
        url: "https://docs.qwencloud.com/token-plan/personal/token-plan-personal-overview.md",
        providers: &["alibaba-token-plan"],
        default_utc_offset_min: 8 * 60,
        anchor: "Model ID",
    },
    PromoSource {
        url: "https://help.aliyun.com/en/model-studio/token-plan-personal-overview",
        providers: &["alibaba-token-plan-cn"],
        default_utc_offset_min: 8 * 60,
        anchor: "Model ID",
    },
];

/// The tooltip note the table carries for `provider`.
pub(crate) fn note_for(provider: &str) -> String {
    BUILTIN
        .iter()
        .find(|p| p.providers.contains(&provider))
        .map(|p| p.note.to_string())
        .unwrap_or_default()
}

/// The shipped window for `model` at `provider`.
pub(crate) fn lookup(provider: &str, model: &str) -> Option<Promo> {
    let promo = BUILTIN
        .iter()
        .find(|p| p.providers.contains(&provider) && p.models.contains(&model))?;
    Some(Promo {
        percent: promo.percent,
        from_min: promo.from_min,
        to_min: promo.to_min,
        utc_offset_min: promo.utc_offset_min,
        note: promo.note.to_string(),
    })
}

#[cfg(test)]
#[path = "builtin_promos_tests.rs"]
mod builtin_promos_tests;
