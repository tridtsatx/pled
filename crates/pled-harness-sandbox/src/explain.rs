//! The message a refused file operation shows the model: what was refused, the
//! rule behind it, and what the user can change to allow it.

use std::path::{Path, PathBuf};

use pled_harness_types::{Access, SandboxPreset};

use crate::check::{Denied, DenyReason};
use crate::fsresolve::{is_within, resolve_path};
use crate::presets::preset_paths;
use crate::resolve::HostOs;

/// `denied` followed by the way out. Presets are matched against `$HOME`
/// (the home directory resolution used); with no usable `$HOME` only the
/// setting names are given.
pub fn explain_denial(denied: &Denied) -> String {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    explain_denial_with(denied, home.as_deref(), HostOs::current())
}

pub(crate) fn explain_denial_with(denied: &Denied, home: Option<&Path>, os: HostOs) -> String {
    let presets = |lifting: bool| -> Vec<SandboxPreset> {
        home.map(|home| presets_for(&denied.path, denied.access, lifting, home, os))
            .unwrap_or_default()
    };
    let advice = match &denied.reason {
        DenyReason::Unresolvable(_) => {
            "Use a path without '..' after a missing directory and without dangling symlinks."
                .to_owned()
        }
        DenyReason::Secret { .. } => {
            let lifting = presets(true);
            if lifting.is_empty() {
                "Credentials stay out of reach in default and strict mode. The user can drop \
                 their own entry from sandbox.deny_read, or switch sandbox.mode to off in \
                 Settings > Sandbox."
                    .to_owned()
            } else {
                format!(
                    "The user can allow it by turning on {} in Settings > Sandbox.",
                    preset_list(&lifting)
                )
            }
        }
        DenyReason::ReadOnly { .. } => "This file is write-protected (.git/config, .git/hooks, \
            .pled/sandbox.toml, pled's own settings): the user has to change it themselves, \
            outside the agent."
            .to_owned(),
        DenyReason::ContainsProtected { .. } => {
            "Remove the files inside it one by one and leave the protected path alone.".to_owned()
        }
        DenyReason::OutsideWritableRoots => {
            let covering = presets(false);
            let mut text = String::from(
                "The user can allow it by adding the directory to sandbox.allow_write",
            );
            if !covering.is_empty() {
                text.push_str(&format!(" or turning on {}", preset_list(&covering)));
            }
            text.push_str(" in Settings > Sandbox.");
            text
        }
        DenyReason::OutsideVisibleRoots => {
            let covering = presets(false);
            let mut text =
                String::from("The user can show it by adding the directory to sandbox.allow_read");
            if !covering.is_empty() {
                text.push_str(&format!(" or turning on {}", preset_list(&covering)));
            }
            text.push_str(" in Settings > Sandbox, or leave strict mode.");
            text
        }
    };
    format!(
        "{denied}. {advice} This was refused by the sandbox, not by the user: do not retry the \
         same path."
    )
}

fn preset_list(presets: &[SandboxPreset]) -> String {
    presets
        .iter()
        .map(|preset| {
            format!(
                "the {} preset (sandbox.presets.{})",
                preset.label(),
                preset.key()
            )
        })
        .collect::<Vec<_>>()
        .join(" or ")
}

/// Presets whose directories contain `path` (`lifting`: whose lifted secret
/// entry contains it, for a refused secret).
fn presets_for(
    path: &Path,
    access: Access,
    lifting: bool,
    home: &Path,
    os: HostOs,
) -> Vec<SandboxPreset> {
    let fold = os.case_insensitive_paths();
    let resolved = |entries: &[&str]| -> Vec<PathBuf> {
        entries
            .iter()
            .filter_map(|entry| entry.strip_prefix("~/"))
            .filter_map(|rest| resolve_path(&home.join(rest)).ok())
            .collect()
    };
    SandboxPreset::ALL
        .into_iter()
        .filter(|preset| {
            let paths = preset_paths(*preset, os);
            let roots = if lifting {
                resolved(paths.unprotect)
            } else {
                match access {
                    Access::Write => resolved(paths.write),
                    Access::Read => resolved(&[paths.read, paths.write].concat()),
                }
            };
            roots.iter().any(|root| is_within(path, root, fold))
        })
        .collect()
}

#[cfg(test)]
#[path = "explain_tests.rs"]
mod explain_tests;
