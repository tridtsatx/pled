//! Sandbox policy resolution and in-process path checks.
//!
//! # What this crate is
//!
//! The pure data model lives in `pled-harness-types` ([`SandboxConfig`],
//! [`SandboxPolicy`], ...). This crate turns the user's `[sandbox]` config, the
//! repository's `.pled/sandbox.toml` and the built-in lists into one resolved
//! [`SandboxPolicy`] per session ([`resolve_policy`]) and answers "may this
//! path be read/written?" ([`check_path`], [`check_remove`]). It also prepares
//! OS-specific launches for the enforcement layers below.
//! It is a crate of its own, not part of `pled-harness-config`, because the file
//! tools, the exec layer and the MCP client all need the checks and none of
//! them should pull in config loading, a file watcher and tokio for it.
//!
//! # Modes
//!
//! - `off`: nothing is enforced; every check passes.
//! - `default`: reads everywhere except `denied_read` (secrets); writes only
//!   under `writable_roots` (project, session tmp, allowed dirs, enabled
//!   presets' caches); network on.
//! - `strict`: visible = `read_only_roots` + `writable_roots` only (system dirs,
//!   project, allowed dirs, enabled presets; the home directory is hidden);
//!   network `Blocked` or `Allowlist` (never full).
//!
//! # Presets
//!
//! `[sandbox.presets]` switches (`SandboxPreset`) hold the per-toolchain paths
//! (`rust`, `node`, `python`, `go`, `java`: install dirs read-only, caches
//! writable, in both enforced modes) and the credential exceptions
//! (`github_cli`, `npm_auth`: lift exactly their own entry of the built-in
//! secret list). A path a machine does not have stays in the policy and is
//! skipped by the OS runner; resolution never creates anything.
//!
//! # Git
//!
//! `.git/config`, `.git/config.worktree` and `.git/hooks` are read-only in both
//! enforced modes (git runs code named there). For a linked worktree the
//! repository's common git directory is writable, but only after its backlink
//! to this project's `.git` file is verified; the `.git` file itself is
//! read-only. An unverifiable link is a [`ResolveWarning::WorktreeUnverified`].
//!
//! In every enforced mode **deny beats allow**: nothing under `denied_read` is
//! readable or writable; nothing under `denied_write` is modifiable, deletable
//! or renameable, and neither is an ancestor of it.
//!
//! # Project file and consent
//!
//! `.pled/sandbox.toml` is attacker-controlled input (a cloned repository).
//! Its `deny_read`/`deny_write` can only take access away and always apply.
//! Its `allow_read`/`allow_write`/`network_allow` apply only while the
//! [`ConsentStore`] has an approval for this project root, file content and
//! resolved grants. Editing the file or retargeting a grant invalidates it.
//! Unapproved grants are returned as [`Resolved::pending_consent`] for the UI.
//! The policy itself write-protects the file, the consent store and pled's
//! config, so a command cannot approve or widen itself.
//!
//! # Contract for the enforcement layers (phase 2)
//!
//! All paths in the policy are absolute and canonical. A root may not exist.
//!
//! **Linux runner (bubblewrap)** for bash, background tasks and MCP stdio
//! servers: build the mount tree from the policy. `ReadScope::Everywhere`:
//! `--ro-bind / /`; `ReadScope::Listed`: an empty root with the read-only trees
//! and the host's top-level symlinks (`/bin`, `/lib`, `/lib64` -> `usr/...`).
//! Bind granted children of `/tmp` after its tmpfs. Omit roots under a read
//! deny and bind writable roots under a write deny read-only. Inside writable
//! trees, overlay `denied_write` entries with `--ro-bind` of themselves and
//! `denied_read` entries with an empty tmpfs (dir) or `/dev/null` (file) so a
//! denied path looks empty rather than failing. Mount `/proc` and a minimal
//! `/dev`. Set `TMPDIR`, `TMP`, `TEMP` to `tmp_dir`. `NetworkPolicy::Blocked`:
//! `--unshare-net`; `Allowlist`: `--unshare-net` plus a loopback bridge to the
//! host proxy that enforces the domains. Always `--die-with-parent` and
//! `--new-session`.
//!
//! **macOS runner (Seatbelt)**: `(deny default)`, then allow reads per
//! `read_scope`, writes to `writable_roots`, then *deny after allow* for
//! `denied_read` (read and write) and `denied_write` (`file-write*`, including
//! unlink and rename of the entry and of its ancestors). `network` likewise.
//! Seatbelt matches the vnode path, so the policy's canonical paths are the
//! right ones; there is no mount namespace, so `TMPDIR` is the only tmp.
//!
//! **In-process file tools**: call [`check_path`] with [`Access::Read`] /
//! [`Access::Write`] and operate on the returned resolved path; use
//! [`check_remove`] for the source of a delete or rename; check both ends of a
//! rename/copy. A tool that walks directories (grep, glob, ls -R) must call
//! [`check_path`] per entry and skip refused subtrees: ancestors of a denied
//! path are listable.
//!
//! **Nested sandboxes** (pled already inside bwrap, a container, Seatbelt):
//! creating the OS sandbox may fail. `strict` ([`SandboxPolicy::os_sandbox_required`])
//! then refuses to run commands, with a message that names the cause and the
//! way out (`sandbox.mode`). `default` degrades to the in-process checks for the
//! file tools, runs commands unconfined, and shows a warning once per session.
//!
//! Runners report whether the OS layer works through [`report_os_sandbox`]
//! ([`OsSandboxStatus`]); the session reads it with [`os_sandbox_status`].
//!
//! **Linux runner, as built** ([`wrap_command`], [`SandboxLaunch`]): the spawn
//! site builds a plain `std::process::Command`, wraps it, then sets stdio,
//! process group and `pre_exec` on the result. `/tmp` is a 256 MiB tmpfs, the
//! session's `tmp_dir` is bound at its own path, `--cap-drop ALL`, and a
//! `denied_read` directory is a read-only tmpfs. In `strict` the home directory
//! is an empty tmpfs and `denied_*` entries outside the visible roots are not
//! mounted at all. `network = allowlist` additionally needs a [`NetBridge`]:
//! the command runs as `pled sandbox-bridge ... -- <cmd>` and gets
//! `HTTP(S)_PROXY`/`ALL_PROXY` pointing at `127.0.0.1:3128`. The probe
//! ([`probe_os_sandbox`]) runs `bwrap` once per process and publishes the result
//! through [`report_os_sandbox`].
//!
//! **macOS runner, as built** (`macos/`, [`wrap_command`]): the command becomes
//! `/usr/bin/sandbox-exec -p <profile> -D<KEY>=<path>... -- <program> <args>`.
//! Paths reach the SBPL profile only as `-D` parameters, normalized through
//! symlinks (`/tmp` -> `/private/tmp`). `default` reads everywhere and writes
//! `writable_roots`; `strict` lists the visible roots (plus metadata of their
//! parents so `realpath` works) and adds nothing for the home directory. A
//! denied path fails with EPERM (no mount namespace to make it look empty), a
//! masked unix socket is made unconnectable, and the ancestors of a read-only
//! entry cannot be renamed or unlinked. Strict mode permits only named Unix
//! sockets (enabled presets and the session CLI). With `allowlist`, the relay
//! (`pled sandbox-bridge`) also needs the proxy socket and a free loopback
//! port chosen per command (in the `HTTP(S)_PROXY` variables), since there is
//! no network namespace. The probe ([`probe_os_sandbox`]) runs the
//! base profile around `/usr/bin/true`: a nested Seatbelt makes `sandbox_apply`
//! fail, which is reported as unavailable. Ported from OpenAI Codex's Seatbelt
//! runner (Apache-2.0); see `macos/profile.rs`. Not covered: the system
//! services the base and network policies allow (`SecurityServer` and `trustd`
//! for TLS, with network on) are reachable, so a keychain item is protected by
//! the keychain's own access control rather than by the sandbox; and Seatbelt
//! matches the on-disk case of a path on case-insensitive volumes.
//!
//! **Windows runner, as built** (`windows/`, [`wrap_command`]): ported from
//! OpenAI Codex's unelevated `windows-sandbox-rs` (Apache-2.0,
//! <https://github.com/openai/codex>). `CreateProcessAsUserW` starts the
//! embedded shell worker or MCP stdio server on a private desktop with a
//! restricted primary token, in exec's existing kill-on-close, memory-capped
//! job. Only stdin, stdout and stderr handles are passed. Descendants inherit
//! confinement; `off` retains ordinary spawning. A real `cmd.exe` probe checks
//! creation, an allowed write, an outside write and a denied read in a temporary
//! tree. A failed probe follows the `default`/`strict` fallback above. A
//! per-launch setup failure refuses that command rather than retrying bare.
//!
//! The extra access check uses a fresh capability SID per job plus Users,
//! Everyone and the logon SID for system files and the window station. New
//! IPC objects default to the owner and this capability only. The startup
//! desktop is private, but the logon session and window station are shared.
//! Unlike Codex's write-only restriction it checks reads too: private files
//! outside granted trees can be unreadable even in `default`. Both modes grant
//! reads on explicit roots and writes on writable roots including session tmp
//! (`TEMP`, `TMP`, `TMPDIR`). This is **not** a namespace: existing ACLs for
//! those shared SIDs can expose paths even in `strict`, including writes on
//! publicly writable objects. Registry, devices, IPC and user services are not
//! filtered by path. File tools still apply the full policy.
//!
//! Inheritable allow and deny ACEs change the real DACLs, including those of
//! existing secrets, and can be expensive on large trees. A write grant never
//! includes delete-child. Existing denied entries and deletion of their ancestors
//! inside writable trees are protected at launch. Missing paths are not created:
//! a newly created or replaced entry, a move, a hard link, a protected child
//! DACL or disabled inheritance can defeat propagation. Explicit reparse points,
//! changed targets, multi-link files, NULL DACLs and non-ACL volumes fail setup.
//! Rollback and job teardown remove only this SID's explicit entries from the
//! pinned objects, never restore a stale ACL snapshot. A daemon crash, external
//! ACL edits, moved descendants or cleanup failures can leave inert ACEs; no
//! future launch reuses their SID. Protection is point-in-time, not continuous.
//!
//! Windows has **no OS network block** here. `Blocked` sets offline variables
//! and a dead proxy address; `Allowlist` points at the session's HTTP/CONNECT
//! proxy on an ephemeral loopback port (also reachable by other local clients).
//! Programs can ignore or change these variables and use sockets directly.
//! Both clients show the limitation as a warning, not a launch refusal.
//!
//! **Known limits**: a check is a point-in-time answer (swap a directory for a
//! symlink between check and use and only the OS layer saves you); hard links
//! to a denied file are not detected; the macOS case-insensitive comparison
//! does not fold Unicode normalization (NFC/NFD).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod check;
mod consent;
mod defaults;
mod expand;
mod explain;
mod fsresolve;
mod gitdir;
// Seatbelt shares the Linux runner's proxy environment.
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux;
mod lists;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod macos;
mod os_status;
mod presets;
mod project;
mod resolve;
#[cfg(unix)]
mod selftest;
mod status;
#[cfg(test)]
mod testkit;
mod tmp;
#[cfg(windows)]
pub mod windows;
mod wrap;

pub use check::{Denied, DenyReason, check_path, check_remove};
pub use consent::{Approval, ConsentError, ConsentStore, MAX_APPROVALS};
pub use defaults::{builtin_deny_read, system_read_roots};
pub use explain::explain_denial;
pub use fsresolve::{PathError, is_within, resolve_path};
pub use lists::{EntryOrigin, ResolveWarning};
pub use os_status::{OsSandboxStatus, os_sandbox_status, report_os_sandbox};
pub use project::{
    MAX_PROJECT_FILE_BYTES, PROJECT_FILE_REL, ProjectFile, ProjectFileError, ProjectRules,
    load_project_file, parse_project_file,
};
pub use resolve::{
    HostOs, PendingConsent, ResolveEnv, ResolveError, ResolveRequest, Resolved, resolve_policy,
};
pub use status::sandbox_status;
pub use tmp::{create_private_tmp, private_tmp_path, remove_private_tmp};
pub use wrap::{NetBridge, SandboxLaunch, WrapError, probe_os_sandbox, wrap_command};

// The types the API speaks, so a consumer needs one import.
pub use pled_harness_types::{
    Access, NetworkPolicy, ReadScope, SandboxConfig, SandboxMode, SandboxNetwork, SandboxPolicy,
    SandboxPreset, SandboxPresets, SandboxStatus,
};
