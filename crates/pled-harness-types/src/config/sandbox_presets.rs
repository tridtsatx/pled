//! `[sandbox.presets]`: one switch per toolchain or credential family.
//!
//! A toolchain preset (`rust`, `node`, `python`, `go`, `java`) makes the
//! directories that toolchain needs reachable: its install and tool dirs
//! read-only, its package caches writable. A credential preset (`github_cli`,
//! `npm_auth`) lifts one entry of the built-in secret list (`~/.config/gh`,
//! `~/.npmrc` and the yarn/pnpm token files), because a user who wants the agent
//! to use `gh` or publish to npm has to hand it the token.
//!
//! This is only the shape; the directories live in `pled-harness-sandbox`.

use serde::{Deserialize, Serialize};

/// One preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SandboxPreset {
    Rust,
    Node,
    Python,
    Go,
    Java,
    GithubCli,
    NpmAuth,
    Docker,
    SshAgent,
}

impl SandboxPreset {
    /// Every preset, toolchains first, in settings order.
    pub const ALL: [SandboxPreset; 9] = [
        Self::Rust,
        Self::Node,
        Self::Python,
        Self::Go,
        Self::Java,
        Self::GithubCli,
        Self::NpmAuth,
        Self::Docker,
        Self::SshAgent,
    ];

    /// The `[sandbox.presets]` key, also the tail of the settings key
    /// `sandbox.presets.<key>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Node => "node",
            Self::Python => "python",
            Self::Go => "go",
            Self::Java => "java",
            Self::GithubCli => "github_cli",
            Self::NpmAuth => "npm_auth",
            Self::Docker => "docker",
            Self::SshAgent => "ssh_agent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Node => "Node.js",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::GithubCli => "GitHub CLI",
            Self::NpmAuth => "npm / yarn / pnpm auth",
            Self::Docker => "Docker / Podman sockets",
            Self::SshAgent => "SSH and GPG agents",
        }
    }

    /// What enabling it opens, one sentence.
    pub fn description(self) -> &'static str {
        match self {
            Self::Rust => {
                "rustup and cargo binaries read-only; cargo registry and git caches writable"
            }
            Self::Node => {
                "npm, pnpm, yarn and bun caches writable; nvm, volta and bun binaries read-only"
            }
            Self::Python => {
                "pip and uv caches writable; pyenv and uv-managed interpreters read-only"
            }
            Self::Go => "module and build caches writable; GOPATH binaries read-only",
            Self::Java => "gradle and maven caches writable; sdkman installs read-only",
            Self::GithubCli => {
                "lets commands and file tools read and write ~/.config/gh, which holds the gh login token"
            }
            Self::NpmAuth => {
                "lets commands and file tools read ~/.npmrc, ~/.yarnrc and the pnpm auth file, which hold registry tokens"
            }
            Self::Docker => {
                "lets commands reach the docker, podman and containerd sockets, which give root-equivalent control of the machine"
            }
            Self::SshAgent => {
                "lets commands use the running ssh-agent, gpg-agent and keyring sockets, so they can sign and authenticate with your keys"
            }
        }
    }

    /// Whether it opens a credential file rather than a toolchain directory.
    pub fn is_credential(self) -> bool {
        match self {
            Self::GithubCli | Self::NpmAuth | Self::Docker | Self::SshAgent => true,
            Self::Rust | Self::Node | Self::Python | Self::Go | Self::Java => false,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.key() == raw.trim())
    }
}

/// Which presets are on. Toolchain presets default to on (a build should work
/// out of the box; paths a machine does not have are skipped), credential
/// presets to off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxPresets {
    pub rust: bool,
    pub node: bool,
    pub python: bool,
    pub go: bool,
    pub java: bool,
    pub github_cli: bool,
    pub npm_auth: bool,
    pub docker: bool,
    pub ssh_agent: bool,
}

impl Default for SandboxPresets {
    fn default() -> Self {
        Self {
            rust: true,
            node: true,
            python: true,
            go: true,
            java: true,
            github_cli: false,
            npm_auth: false,
            docker: false,
            ssh_agent: false,
        }
    }
}

impl SandboxPresets {
    pub fn is_enabled(&self, preset: SandboxPreset) -> bool {
        match preset {
            SandboxPreset::Rust => self.rust,
            SandboxPreset::Node => self.node,
            SandboxPreset::Python => self.python,
            SandboxPreset::Go => self.go,
            SandboxPreset::Java => self.java,
            SandboxPreset::GithubCli => self.github_cli,
            SandboxPreset::NpmAuth => self.npm_auth,
            SandboxPreset::Docker => self.docker,
            SandboxPreset::SshAgent => self.ssh_agent,
        }
    }

    pub fn set(&mut self, preset: SandboxPreset, enabled: bool) {
        let slot = match preset {
            SandboxPreset::Rust => &mut self.rust,
            SandboxPreset::Node => &mut self.node,
            SandboxPreset::Python => &mut self.python,
            SandboxPreset::Go => &mut self.go,
            SandboxPreset::Java => &mut self.java,
            SandboxPreset::GithubCli => &mut self.github_cli,
            SandboxPreset::NpmAuth => &mut self.npm_auth,
            SandboxPreset::Docker => &mut self.docker,
            SandboxPreset::SshAgent => &mut self.ssh_agent,
        };
        *slot = enabled;
    }

    /// The enabled presets, in [`SandboxPreset::ALL`] order.
    pub fn enabled(&self) -> impl Iterator<Item = SandboxPreset> + '_ {
        SandboxPreset::ALL
            .into_iter()
            .filter(|preset| self.is_enabled(*preset))
    }
}

#[cfg(test)]
#[path = "sandbox_presets_tests.rs"]
mod sandbox_presets_tests;
