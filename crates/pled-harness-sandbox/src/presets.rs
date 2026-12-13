//! The directories behind each [`SandboxPreset`]. Data only; entries are
//! `~/...` and may not exist (a toolchain the machine does not have): missing
//! roots stay in the policy and the OS runner skips them, nothing is created.

use pled_harness_types::SandboxPreset;

use crate::resolve::HostOs;

/// What turning a preset on does.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PresetPaths {
    /// Visible read-only in `strict` mode (`default` already reads everywhere).
    pub read: &'static [&'static str],
    /// Writable in both modes.
    pub write: &'static [&'static str],
    /// Built-in secret entries it lifts, exactly these and nothing under or above them.
    pub unprotect: &'static [&'static str],
}

const NONE: &[&str] = &[];

pub(crate) fn preset_paths(preset: SandboxPreset, os: HostOs) -> PresetPaths {
    let mac = matches!(os, HostOs::Macos);
    match preset {
        SandboxPreset::Rust => PresetPaths {
            read: &["~/.rustup", "~/.cargo/bin"],
            write: &["~/.cargo/registry", "~/.cargo/git"],
            unprotect: NONE,
        },
        SandboxPreset::Node => PresetPaths {
            read: &[
                "~/.nvm",
                "~/.volta",
                "~/.fnm",
                "~/.local/share/fnm",
                "~/.bun/bin",
            ],
            write: if mac {
                &[
                    "~/.npm",
                    "~/.cache/pnpm",
                    "~/.local/share/pnpm",
                    "~/.cache/yarn",
                    "~/.bun/install/cache",
                    "~/Library/Caches/pnpm",
                    "~/Library/Caches/Yarn",
                    "~/Library/pnpm",
                ]
            } else {
                &[
                    "~/.npm",
                    "~/.cache/pnpm",
                    "~/.local/share/pnpm",
                    "~/.cache/yarn",
                    "~/.bun/install/cache",
                ]
            },
            unprotect: NONE,
        },
        SandboxPreset::Python => PresetPaths {
            read: &["~/.pyenv", "~/.local/share/uv"],
            write: if mac {
                &[
                    "~/.cache/pip",
                    "~/.cache/uv",
                    "~/Library/Caches/pip",
                    "~/Library/Caches/uv",
                ]
            } else {
                &["~/.cache/pip", "~/.cache/uv"]
            },
            unprotect: NONE,
        },
        SandboxPreset::Go => PresetPaths {
            read: &["~/go/bin"],
            write: if mac {
                &[
                    "~/go/pkg/mod",
                    "~/.cache/go-build",
                    "~/Library/Caches/go-build",
                ]
            } else {
                &["~/go/pkg/mod", "~/.cache/go-build"]
            },
            unprotect: NONE,
        },
        SandboxPreset::Java => PresetPaths {
            read: &["~/.sdkman"],
            write: &["~/.gradle", "~/.m2/repository"],
            unprotect: NONE,
        },
        SandboxPreset::GithubCli => PresetPaths {
            read: &["~/.config/gh"],
            write: &["~/.config/gh"],
            unprotect: &["~/.config/gh"],
        },
        // Host sockets are resolved per machine (`$XDG_RUNTIME_DIR`, `$SSH_AUTH_SOCK`)
        // in `resolve_policy`, not listed here.
        SandboxPreset::Docker | SandboxPreset::SshAgent => PresetPaths::default(),
        SandboxPreset::NpmAuth => {
            const TOKENS: &[&str] = &[
                "~/.npmrc",
                "~/.yarnrc",
                "~/.yarnrc.yml",
                "~/.config/pnpm/auth.ini",
            ];
            PresetPaths {
                read: TOKENS,
                write: NONE,
                unprotect: TOKENS,
            }
        }
    }
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod presets_tests;
