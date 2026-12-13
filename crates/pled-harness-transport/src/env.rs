//! Child-process environment hygiene for external CLI transports.
//!
//! Strips billing/auth/endpoint/model overrides and Pled Harness's own provider
//! secrets (`*_API_KEY`) from the inherited daemon environment before spawning
//! `claude` or `agy`, then applies transport-required and caller-configured
//! `extra_env` variables. [`crate::launcher::command`] applies the result to a command.

use std::ffi::OsString;

/// Provider secret env vars used by Pled Harness's built-in API providers
/// (`pled-harness-provider/src/builtin.rs`). Never forwarded to external CLIs.
pub(crate) const PLED_PROVIDER_SECRET_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "MOONSHOT_API_KEY",
    "KIMI_API_KEY",
    "ZAI_API_KEY",
    "OPENCODE_API_KEY",
    "GEMINI_API_KEY",
];

/// Environment variables that redirect Claude Code authentication, billing,
/// endpoints, cloud backends, or model/effort selection away from the user's
/// Claude.ai subscription (`target/agent-logs/transport-research/claude/doc_env-vars.md`).
pub(crate) const CLAUDE_STRIP_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_ORGANIZATION_ID",
    "ANTHROPIC_WORKSPACE_ID",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_AWS_API_KEY",
    "ANTHROPIC_AWS_BASE_URL",
    "ANTHROPIC_AWS_WORKSPACE_ID",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "ANTHROPIC_GOOGLE_CLOUD_BASE_URL",
    "ANTHROPIC_GOOGLE_CLOUD_LOCATION",
    "ANTHROPIC_GOOGLE_CLOUD_PROJECT",
    "ANTHROPIC_GOOGLE_CLOUD_WORKSPACE_ID",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "AWS_BEARER_TOKEN_BEDROCK",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
    "CLAUDE_CODE_SKIP_ANTHROPIC_AWS_AUTH",
    "CLAUDE_CODE_SKIP_ANTHROPIC_GOOGLE_CLOUD_AUTH",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_EFFORT_LEVEL",
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
];

/// Environment variables that switch Antigravity (`agy`) off the user's Google
/// subscription onto Gemini Developer API keys, Vertex AI, Enterprise gateways,
/// or custom endpoints (verified from `agy` CLI strings and changelog).
pub(crate) const AGY_STRIP_ENV: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_GENAI_USE_ENTERPRISE",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_GEMINI_BASE_URL",
    "GOOGLE_VERTEX_BASE_URL",
    "GEMINI_DEFAULT_PROJECT",
];

/// Whether two environment variable names are the same variable: Windows ignores case
/// (`Path` is `PATH`), elsewhere names are exact. `windows` is `cfg!(windows)`, a parameter so
/// the rule is tested on every OS.
fn same_name(a: &str, b: &str, windows: bool) -> bool {
    if windows {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn should_strip_inherited(key: &str, strip_exact: &[&str], windows: bool) -> bool {
    if strip_exact
        .iter()
        .chain(PLED_PROVIDER_SECRET_ENV)
        .any(|name| same_name(name, key, windows))
    {
        return true;
    }
    // Strip any `*_API_KEY` env var (including user-configured custom Pled Harness providers)
    // so daemon provider credentials never leak into external CLIs.
    key.len() > "_API_KEY".len()
        && key[key.len() - "_API_KEY".len()..].eq_ignore_ascii_case("_API_KEY")
}

/// Build a sanitized child environment from an inherited environment iterator.
///
/// Order of precedence (later entries win):
/// 1. Inherited entries not matched by `strip_exact`, [`PLED_PROVIDER_SECRET_ENV`],
///    or `*_API_KEY`.
/// 2. `forced` transport-required defaults (e.g. disabling CLI auto-compaction).
/// 3. `extra` explicit overrides from transport config.
///
/// Names are compared the way the OS does: on Windows `anthropic_base_url` is
/// `ANTHROPIC_BASE_URL`, so it is stripped and a `forced` or `extra` value replaces it.
pub(crate) fn sanitize_env<I>(
    inherited: I,
    strip_exact: &[&str],
    forced: &[(&str, &str)],
    extra: &[(String, String)],
) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    sanitize_env_for(inherited, strip_exact, forced, extra, cfg!(windows))
}

fn sanitize_env_for<I>(
    inherited: I,
    strip_exact: &[&str],
    forced: &[(&str, &str)],
    extra: &[(String, String)],
    windows: bool,
) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let mut out: Vec<(OsString, OsString)> = inherited
        .into_iter()
        .filter(|(k, _)| match k.to_str() {
            Some(s) => !should_strip_inherited(s, strip_exact, windows),
            None => true,
        })
        .collect();

    for (k, v) in forced {
        upsert_env(&mut out, OsString::from(k), OsString::from(v), windows);
    }
    for (k, v) in extra {
        upsert_env(&mut out, OsString::from(k), OsString::from(v), windows);
    }
    out
}

fn upsert_env(env: &mut Vec<(OsString, OsString)>, key: OsString, val: OsString, windows: bool) {
    let same = |existing: &OsString| {
        if windows {
            existing.eq_ignore_ascii_case(&key)
        } else {
            *existing == key
        }
    };
    if let Some((_, existing)) = env.iter_mut().find(|(k, _)| same(k)) {
        *existing = val;
    } else {
        env.push((key, val));
    }
}

#[cfg(test)]
#[path = "env_tests.rs"]
mod env_tests;
