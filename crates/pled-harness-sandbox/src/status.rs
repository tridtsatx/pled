//! The client-facing view of a resolution ([`SandboxStatus`]).

use pled_harness_i18n::t;
use pled_harness_types::{
    SANDBOX_STATUS_MAX_ITEMS, SandboxConsentRequest, SandboxDegraded, SandboxMode, SandboxStatus,
};

use crate::lists::{EntryOrigin, ResolveWarning};
use crate::os_status::OsSandboxStatus;
use crate::resolve::{PendingConsent, Resolved};

/// Longest warning line sent to a client.
const WARNING_MAX_CHARS: usize = 300;

const MAX_WARNINGS: usize = 64;

impl PendingConsent {
    /// Never issue an approval token for a partial or lossy preview. Even with
    /// JSON escaping, 512 paths of 4096 bytes each fit the 8 MiB transport.
    pub fn review_key(&self) -> Option<&str> {
        if self.allow_read.len() > SANDBOX_STATUS_MAX_ITEMS
            || self.allow_write.len() > SANDBOX_STATUS_MAX_ITEMS
            || self.network_allow.len() > SANDBOX_STATUS_MAX_ITEMS
            || self.allow_read.iter().chain(&self.allow_write).any(|p| {
                p.to_str()
                    .is_none_or(|s| s.len() > 4096 || s.contains(char::is_control))
            })
        {
            return None;
        }
        Some(&self.sha256)
    }

    pub fn to_request(&self) -> Option<SandboxConsentRequest> {
        Some(SandboxConsentRequest {
            sha256: self.review_key()?.to_owned(),
            project_root: self.project_root.clone(),
            file: self.file.clone(),
            allow_read: self.allow_read.clone(),
            allow_write: self.allow_write.clone(),
            network_allow: self.network_allow.clone(),
        })
    }
}

fn origin_label(origin: EntryOrigin) -> String {
    match origin {
        EntryOrigin::Builtin => t!("sandbox-builtin"),
        EntryOrigin::Config | EntryOrigin::ProjectFile => origin.to_string(),
    }
}

fn warning_line(warning: &ResolveWarning) -> String {
    let line = match warning {
        ResolveWarning::BadEntry {
            origin,
            list,
            entry,
            reason,
        } => t!(
            "sandbox-bad-entry",
            origin = origin_label(*origin),
            list = *list,
            entry = entry,
            reason = reason
        ),
        ResolveWarning::TooManyEntries {
            origin,
            list,
            limit,
        } => t!(
            "sandbox-list-limit",
            origin = origin_label(*origin),
            list = *list,
            limit = *limit
        ),
        ResolveWarning::ProjectFileIgnored(reason) => t!("sandbox-file-ignored", reason = reason),
        ResolveWarning::ProjectRootDenied { root, rule } => t!(
            "sandbox-root-denied",
            root = root.to_string_lossy(),
            rule = rule.to_string_lossy()
        ),
        ResolveWarning::WorktreeUnverified { git_file, reason } => t!(
            "sandbox-worktree-unverified",
            file = git_file.to_string_lossy(),
            reason = reason
        ),
    };
    let mut chars = line.char_indices();
    if let Some((at, _)) = chars.nth(WARNING_MAX_CHARS - 1)
        && chars.next().is_some()
    {
        return format!("{}…", &line[..at]);
    }
    line
}

fn warnings(resolved: &Resolved) -> Vec<String> {
    // Invalid entries must not push the notice about ignored grants off screen.
    let all = &resolved.warnings;
    let is_limit = |w: &&ResolveWarning| matches!(w, ResolveWarning::TooManyEntries { .. });
    let count = if all.len() > MAX_WARNINGS {
        MAX_WARNINGS - 1
    } else {
        all.len()
    };
    let mut lines: Vec<_> = all
        .iter()
        .filter(is_limit)
        .chain(all.iter().filter(|w| !is_limit(w)))
        .take(count)
        .map(warning_line)
        .collect();
    if count < all.len() {
        lines.push(t!("sandbox-more-warnings", count = all.len() - count));
    }
    lines
}

/// The status of `resolved` given what the OS runner reported (`None`: nobody
/// has reported, nothing is claimed).
pub fn sandbox_status(resolved: &Resolved, os: Option<&OsSandboxStatus>) -> SandboxStatus {
    let policy = &resolved.policy;
    let degraded = match (policy.mode, os) {
        (SandboxMode::Off, _) | (_, None | Some(OsSandboxStatus::Available)) => None,
        #[cfg(windows)]
        (_, Some(OsSandboxStatus::Partial { .. })) => None,
        (
            SandboxMode::Default | SandboxMode::Strict,
            Some(OsSandboxStatus::Unavailable { reason }),
        ) => Some(SandboxDegraded {
            reason: reason.clone(),
            commands_refused: policy.os_sandbox_required(),
        }),
    };
    let mut warnings = warnings(resolved);
    // A degraded launch means "unconfined" or "refused" to both clients.
    // A usable but partial runner belongs in the visible warning list instead.
    #[cfg(windows)]
    if policy.is_enforced()
        && let Some(OsSandboxStatus::Partial { reason }) = os
    {
        warnings.insert(0, reason.clone());
    }
    let pending_consent = resolved
        .pending_consent
        .as_ref()
        .and_then(PendingConsent::to_request);
    if resolved.pending_consent.is_some() && pending_consent.is_none() {
        warnings.insert(0, t!("sandbox-incomplete"));
    }
    SandboxStatus {
        mode: policy.mode,
        network: policy.network.clone(),
        project_root: policy.project_root.clone(),
        pending_consent,
        consent_approved: resolved.consent_approved,
        degraded,
        warnings,
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod status_tests;
