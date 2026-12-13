//! `[provider] allowed_models` matching and validation.
//!
//! Each entry is either an exact `provider/model` route or a provider wildcard
//! `provider/*`. An empty list imposes no restriction.

use crate::model::ModelRoute;

/// Maximum length of a single allowlist pattern.
pub const MAX_PATTERN_CHARS: usize = 200;

/// Validate one allowlist entry (`provider/model` or `provider/*`).
pub fn validate_entry(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("allowlist entry cannot be empty".to_owned());
    }
    if trimmed.chars().count() > MAX_PATTERN_CHARS {
        return Err(format!(
            "allowlist entry exceeds {MAX_PATTERN_CHARS} characters"
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("allowlist entry must not contain whitespace or control characters".to_owned());
    }
    let Some((provider, model)) = trimmed.split_once('/') else {
        return Err(format!(
            "'{trimmed}' must look like provider/model or provider/*"
        ));
    };
    if provider.is_empty() || model.is_empty() {
        return Err(format!(
            "'{trimmed}' must look like provider/model or provider/*"
        ));
    }
    if provider.contains('*') {
        return Err(format!(
            "'{trimmed}': provider part cannot contain '*' (use provider/*)"
        ));
    }
    if model != "*" && model.contains('*') {
        return Err(format!(
            "'{trimmed}': only a whole-provider wildcard 'provider/*' is supported"
        ));
    }
    Ok(trimmed.to_owned())
}

/// Parse a comma-separated settings string into trimmed non-empty patterns.
pub fn parse_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether `allowed` imposes any restriction at all.
pub fn is_active(allowed: &[String]) -> bool {
    allowed.iter().any(|s| !s.trim().is_empty())
}

/// Whether `provider` can possibly have any allowed model under `allowed`.
pub fn is_provider_allowed(allowed: &[String], provider: &str) -> bool {
    if !is_active(allowed) {
        return true;
    }
    allowed.iter().any(|raw| {
        let pat = raw.trim();
        pat.split_once('/')
            .is_some_and(|(pat_provider, pat_model)| {
                !pat_model.is_empty() && pat_provider == provider
            })
    })
}

/// Whether `route` is permitted by `allowed` (empty = everything allowed).
pub fn is_model_allowed(allowed: &[String], route: &ModelRoute) -> bool {
    if !is_active(allowed) {
        return true;
    }
    allowed.iter().any(|raw| {
        let pat = raw.trim();
        let Some((pat_provider, pat_model)) = pat.split_once('/') else {
            return false;
        };
        pat_provider == route.provider && (pat_model == "*" || pat_model == route.model)
    })
}

/// Human-readable error naming the rejected route and the active allowlist.
pub fn disallowed_message(route: &ModelRoute, allowed: &[String]) -> String {
    let entries: Vec<&str> = allowed
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let list = entries.join(", ");
    format!("model '{route}' is not allowed by [provider].allowed_models (allowed: {list})")
}

/// Check `route` against `allowed`, returning a clear error message if refused.
pub fn check_model_allowed(allowed: &[String], route: &ModelRoute) -> Result<(), String> {
    if is_model_allowed(allowed, route) {
        Ok(())
    } else {
        Err(disallowed_message(route, allowed))
    }
}

#[cfg(test)]
#[path = "allowlist_tests.rs"]
mod allowlist_tests;
