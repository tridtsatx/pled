//! Builds the [`Report`] of one period from the counters, the pending crashes and the
//! system facts.

use pled_harness_telemetry_wire::{App, Crash, Report, SCHEMA, System};
use pled_harness_types::ClientFrontend;

use crate::counters::{Counters, cap_str};

/// What the build says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFacts {
    pub version: String,
    pub commit: String,
    pub variant: String,
}

impl AppFacts {
    /// From `pled_harness_config::APP_VERSION` (`1.1.0+8e7dc6b`, `.dirty` for an uncommitted tree;
    /// the bare semver without git) and the `PLED_BUILD_VARIANT` the release script bakes in.
    pub fn from_app_version(app_version: &str) -> Self {
        let (version, build) = app_version.split_once('+').unwrap_or((app_version, ""));
        let commit = build.trim_end_matches(".dirty");
        Self {
            version: cap_str(version),
            commit: cap_str(if commit.is_empty() { "unknown" } else { commit }),
            variant: variant(option_env!("PLED_BUILD_VARIANT")).to_string(),
        }
    }
}

/// Only published release channels; never forward a private build label.
pub fn variant(baked: Option<&str>) -> &'static str {
    match baked {
        Some("macos") => "macos",
        Some("v2") => "v2",
        Some("v3") => "v3",
        Some("v4") => "v4",
        Some("musl") => "musl",
        _ => "dev",
    }
}

pub fn build(
    app: &AppFacts,
    system: System,
    counters: &Counters,
    crashes: Vec<Crash>,
    period_start: u64,
    period_end: u64,
) -> Report {
    Report {
        schema: SCHEMA,
        period_start,
        period_end,
        app: App {
            version: app.version.clone(),
            commit: app.commit.clone(),
            variant: app.variant.clone(),
            frontends: counters
                .frontends
                .iter()
                .map(|frontend| {
                    match frontend {
                        ClientFrontend::Gui => "gui",
                        ClientFrontend::Tui => "tui",
                        ClientFrontend::Acp => "acp",
                        ClientFrontend::Run => "run",
                        ClientFrontend::Remote => "remote",
                    }
                    .to_owned()
                })
                .collect(),
        },
        system,
        models: counters.models.clone(),
        tools: counters.tools.clone(),
        bash: counters.bash,
        errors: counters.errors.clone(),
        crashes,
    }
}
