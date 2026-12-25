//! A `[providers.<id>]` table for a builtin id that does not define its own
//! endpoint (no `base_url`) is an overlay: it starts from the builtin and the
//! fields the table sets win. So `[providers.devin]\nproxy = "http://…"` keeps
//! Devin working (its base URL still comes from the account's
//! `api_server_url`) instead of replacing it with an empty OpenAI entry.
//!
//! A table that names a `base_url` defines the endpoint itself and replaces the
//! builtin as before. An overlay whose account is missing is skipped like a
//! synthesized builtin, never a config error.

use std::collections::{BTreeMap, BTreeSet};

use pled_harness_auth::store::AuthStore;
use pled_harness_types::{ProviderConfig, ProviderKind};

/// The builtin `id` stands for: the builtin table, `devin` (base URL from the
/// stored account) and the OpenCode Zen free tier. `None` for other ids.
pub(crate) fn builtin_base(id: &str, store: Option<&AuthStore>) -> Option<ProviderConfig> {
    if let Some(builtin) = crate::builtin::find_builtin(id) {
        return Some(builtin.to_config());
    }
    match id {
        "devin" => Some(ProviderConfig {
            kind: ProviderKind::Devin,
            base_url: store
                .and_then(|s| s.get("devin"))
                .and_then(|acc| acc.extra.get("api_server_url"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            catalog: true,
            ..ProviderConfig::default()
        }),
        "opencode" => Some(crate::registry::opencode_config()),
        _ => None,
    }
}

/// Merge every overlay entry of `providers` with its builtin; returns the ids
/// that were overlays.
pub(crate) fn apply_builtin_overlays(
    providers: &mut BTreeMap<String, ProviderConfig>,
    store: Option<&AuthStore>,
) -> BTreeSet<String> {
    let mut overlays = BTreeSet::new();
    providers.retain(|id, pcfg| {
        if !pcfg.base_url.trim().is_empty() {
            return true;
        }
        if let Some(base) = builtin_base(id, store) {
            *pcfg = overlay(base, pcfg);
            overlays.insert(id.clone());
        } else if pcfg.base_url.is_empty()
            && pcfg.kind == ProviderKind::OpenAi
            && pcfg.dialect.is_none()
            && pcfg.api_key.is_none()
            && pcfg.api_key_env.is_none()
        {
            // Pins and proxy overrides can outlive their builtin. Explicit endpoints
            // and credentials still go through normal configuration validation.
            log::warn!("provider '{id}' skipped: no builtin to override");
            return false;
        }
        true
    });
    overlays
}

/// `user` on top of `base`: a field the user left empty / at its default takes
/// the builtin's value. Exhaustive on purpose — a new `ProviderConfig` field
/// fails to compile here until its merge rule is decided.
///
/// A boolean or number at its default cannot be told apart from an absent
/// one, so `catalog = false` cannot switch a builtin's catalog off (ponytail:
/// the overlay sees values, not keys; track key presence at load if that ever
/// matters).
pub(crate) fn overlay(base: ProviderConfig, user: &ProviderConfig) -> ProviderConfig {
    let ProviderConfig {
        kind,
        dialect,
        base_url,
        path,
        stt_path,
        stt_url,
        api_key_env,
        api_key,
        catalog,
        models,
        context_window,
        reasoning,
        effort_map,
        extra_body,
        headers,
        proxy,
        default_model,
        priority,
        fallbacks,
        timeouts,
        compat,
        zdr,
    } = base;
    let mut out = user.clone();
    if user.kind == ProviderKind::default() && user.dialect.is_none() {
        out.kind = kind;
    }
    out.dialect = user.dialect.or(dialect);
    if user.base_url.trim().is_empty() {
        out.base_url = base_url;
    }
    out.path = user.path.clone().or(path);
    out.stt_path = user.stt_path.clone().or(stt_path);
    out.stt_url = user.stt_url.clone().or(stt_url);
    out.api_key_env = user.api_key_env.clone().or(api_key_env);
    out.api_key = user.api_key.clone().or(api_key);
    out.catalog = user.catalog || catalog;
    if user.models.is_empty() {
        out.models = models;
    } else if user.models.iter().all(|pin| {
        (pin.tier.is_some() || pin.zdr.is_some())
            && pin.display_name.is_none()
            && pin.context_window.is_none()
            && pin.reasoning.is_none()
            && pin.efforts.is_none()
            && pin.max_output_tokens.is_none()
            && pin.vision.is_none()
            && pin.kind.is_none()
            && pin.audio.is_none()
            && pin.supports_tools.is_none()
            && models.iter().any(|m| m.id == pin.id)
    }) {
        // A pin on a shipped fallback isn't a replacement static catalog.
        out.models = models;
        for model in &mut out.models {
            if let Some(pin) = user.models.iter().find(|m| m.id == model.id) {
                model.tier = pin.tier;
                model.zdr = pin.zdr;
            }
        }
    }
    out.context_window = user.context_window.or(context_window);
    out.reasoning = user.reasoning.or(reasoning);
    if user.effort_map.is_empty() {
        out.effort_map = effort_map;
    }
    out.extra_body = user.extra_body.clone().or(extra_body);
    for (name, value) in headers {
        out.headers.entry(name).or_insert(value);
    }
    out.proxy = user.proxy.clone().or(proxy);
    out.default_model = user.default_model.clone().or(default_model);
    if user.priority == 0 {
        out.priority = priority;
    }
    if user.fallbacks.is_empty() {
        out.fallbacks = fallbacks;
    }
    if user.timeouts == Default::default() {
        out.timeouts = timeouts;
    }
    if user.compat == Default::default() {
        out.compat = compat;
    }
    out.zdr = user.zdr.or(zdr);
    out
}

#[cfg(test)]
#[path = "builtin_overlay_tests.rs"]
mod builtin_overlay_tests;
