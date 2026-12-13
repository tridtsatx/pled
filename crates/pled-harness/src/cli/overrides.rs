//! What the flags turn into before a client connects: the attach, the overrides a
//! resumed session takes afterwards and the `pled run` prompt.

use std::io::Read;
use std::path::PathBuf;

use anyhow::Context;
use pled_harness_i18n::t;
use pled_harness_types::{
    Attach, Config, Effort, Mode, ModelRoute, PROMPT_MAX_BYTES, Request, SessionId,
};

pub fn build_attach(
    session: Option<String>,
    continue_latest: bool,
    cwd: PathBuf,
    model: Option<ModelRoute>,
    effort: Option<Effort>,
    mode: Option<Mode>,
) -> Attach {
    match session {
        Some(id) if !id.trim().is_empty() => Attach::Resume {
            session: SessionId::new(id.trim()),
        },
        _ if continue_latest => Attach::Latest { cwd },
        _ => Attach::New {
            cwd,
            model,
            effort,
            mode,
        },
    }
}

/// Overrides an attach cannot carry: `Resume`/`Latest` open a session with its own
/// model, effort and mode, so explicit flags are applied to it afterwards.
pub fn override_requests(
    attach: &Attach,
    model: Option<ModelRoute>,
    effort: Option<Effort>,
    mode: Option<Mode>,
) -> Vec<Request> {
    match attach {
        Attach::New { .. } => Vec::new(),
        Attach::Resume { .. } | Attach::Latest { .. } => model
            .map(Request::SetModel)
            .into_iter()
            .chain(effort.map(|effort| Request::SetEffort { effort }))
            .chain(mode.map(|mode| Request::SetMode { mode }))
            .collect(),
    }
}

/// The `pled run` prompt: the argument, or all of stdin when the argument is
/// `-` or missing and stdin is not a terminal. Bounded by the wire cap.
pub fn resolve_prompt(
    arg: Option<String>,
    stdin: impl Read,
    stdin_is_terminal: bool,
) -> anyhow::Result<String> {
    let from_stdin = match arg {
        Some(prompt) if prompt != "-" => return Ok(prompt),
        Some(_) => true,
        None => !stdin_is_terminal,
    };
    if !from_stdin {
        anyhow::bail!("{}", t!("cli-run-no-prompt"));
    }
    let mut buf = Vec::new();
    stdin
        .take(PROMPT_MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .with_context(|| t!("cli-run-stdin-read-failed"))?;
    if buf.len() > PROMPT_MAX_BYTES {
        anyhow::bail!("{}", t!("cli-run-stdin-too-large", max = PROMPT_MAX_BYTES));
    }
    let prompt = String::from_utf8(buf).with_context(|| t!("cli-run-stdin-invalid-utf8"))?;
    if prompt.trim().is_empty() {
        anyhow::bail!("{}", t!("cli-run-stdin-empty"));
    }
    Ok(prompt)
}

pub fn parse_model_override(
    raw: Option<&str>,
    config: &Config,
) -> anyhow::Result<Option<ModelRoute>> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let default_provider = config
        .default_route()
        .map(|r| r.provider)
        .or_else(|| config.providers.keys().next().cloned());
    // A provider can exist purely because the user logged in to it, with no entry in
    // config.toml; the daemon synthesizes those, so accept them here too.
    let logged_in: Vec<String> = pled_harness_auth::store::AuthStore::load()
        .map(|store| {
            pled_harness_auth::catalog::LOGIN_PROVIDERS
                .iter()
                .filter(|p| store.get(p.id).is_some())
                .map(|p| p.id.to_string())
                .collect()
        })
        .unwrap_or_default();
    // External-cli providers (`claude-sub`, `antigravity`) hold no entry in
    // Pled Harness's AuthStore — the credential lives inside the vendor CLI — so the
    // logged-in scan above never lists them, yet the daemon registers their
    // transports unconditionally. Accept them here the same way.
    let external_cli = pled_harness_auth::catalog::LOGIN_PROVIDERS
        .iter()
        .filter(|p| p.auth_kind == pled_harness_auth::catalog::AuthKind::ExternalCli)
        .map(|p| p.id);
    let known = config
        .providers
        .keys()
        .map(String::as_str)
        .chain(logged_in.iter().map(String::as_str))
        .chain(external_cli);
    let route = ModelRoute::parse(s, known, default_provider.as_deref())
        .or_else(|| ModelRoute::parse_lossy(s))
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-invalid-model", value = s)))?;
    config
        .provider
        .check_model_allowed(&route)
        .map_err(|msg| anyhow::anyhow!("{msg}"))?;
    Ok(Some(route))
}

pub fn parse_effort_override(raw: Option<&str>) -> anyhow::Result<Option<Effort>> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let effort = Effort::parse(s)
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-invalid-effort", value = s)))?;
    Ok(Some(effort))
}

pub fn parse_mode_override(raw: Option<&str>) -> anyhow::Result<Option<Mode>> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let mode =
        Mode::parse(s).ok_or_else(|| anyhow::anyhow!("{}", t!("cli-invalid-mode", value = s)))?;
    Ok(Some(mode))
}
