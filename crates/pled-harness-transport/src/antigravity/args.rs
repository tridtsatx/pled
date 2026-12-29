//! Shared CLI version parsing, wrapper-prefix extraction, and `agy acp` argv builder.

use std::path::Path;

use crate::antigravity::agent_file::AGENT_NAME;
use crate::launcher::cli_path;

/// Parsed semantic version reported by `agy --version` or ACP `agentInfo.version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AgyVersion {
    pub(crate) major: u32,
    pub(crate) minor: u32,
    pub(crate) patch: u32,
}

impl AgyVersion {
    pub(crate) const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses the first `major.minor.patch` token from raw CLI version output.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        for token in raw.split(|c: char| c.is_whitespace() || c == ',' || c == ')') {
            let trimmed = token.trim().trim_start_matches(['v', 'V', '(']);
            let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
            let mut parts = core.split('.');
            let (Some(maj), Some(min), Some(pat), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if let (Ok(major), Ok(minor), Ok(patch)) =
                (maj.parse::<u32>(), min.parse::<u32>(), pat.parse::<u32>())
            {
                return Some(Self::new(major, minor, patch));
            }
        }
        None
    }

    /// `agy >= 1.5.26` isolates Streamable HTTP MCP per session in single-process ACP mode.
    pub(crate) fn supports_single_process_http_mcp(self) -> bool {
        self >= Self::new(1, 5, 26)
    }

    /// `agy >= 1.5.27` supports audio and PDF prompt blocks.
    #[allow(dead_code)]
    pub(crate) fn supports_multimodal_audio_pdf(self) -> bool {
        self >= Self::new(1, 5, 27)
    }

    /// `agy >= 1.5.28` provides `agy login --status` (exit `0` signed in, `1` signed out).
    pub(crate) fn supports_login_status(self) -> bool {
        self >= Self::new(1, 5, 28)
    }
}

/// Returns wrapper arguments before the `"acp"` subcommand (or all args when `"acp"` is absent).
pub(crate) fn cli_prefix_args(args: &[String]) -> &[String] {
    match args.iter().position(|arg| arg == "acp") {
        Some(ix) => &args[..ix],
        None => args,
    }
}

/// Returns whether `args` already contains `--flag` or `--flag=...`.
pub(crate) fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| {
        arg == flag
            || arg
                .strip_prefix(flag)
                .is_some_and(|rest| rest.starts_with('='))
    })
}

/// Builds the argv passed to `agy acp` without duplicating user-supplied flags.
pub(crate) fn build_spawn_args(
    base_args: &[String],
    use_per_session: bool,
    cli_dir_name: &str,
    workspace: &Path,
) -> Vec<String> {
    let mut args = base_args.to_vec();
    if use_per_session && !has_flag(&args, "--process-per-session") {
        args.push("--process-per-session".to_string());
    }
    if !cli_dir_name.is_empty() && !has_flag(&args, "--cli_dir_name") {
        args.push("--cli_dir_name".to_string());
        args.push(cli_dir_name.to_string());
    }
    // Go's `flag` package requires `=false` for false booleans; omit built-in
    // agy skills/plugins (swarm, automation, etc.) from Pled's managed agent.
    if !has_flag(&args, "--include-default-customizations") {
        args.push("--include-default-customizations=false".to_string());
    }
    args.push("--add-dir".to_string());
    args.push(cli_path(workspace));
    args.push("--agent".to_string());
    args.push(AGENT_NAME.to_string());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_versions_and_capability_thresholds() {
        assert_eq!(
            AgyVersion::parse("1.5.24\n"),
            Some(AgyVersion::new(1, 5, 24))
        );
        assert_eq!(
            AgyVersion::parse("agy v1.5.28-rc1"),
            Some(AgyVersion::new(1, 5, 28))
        );
        assert_eq!(AgyVersion::parse("not a version"), None);

        let v24 = AgyVersion::new(1, 5, 24);
        assert!(!v24.supports_single_process_http_mcp());
        assert!(!v24.supports_multimodal_audio_pdf());
        assert!(!v24.supports_login_status());

        let v26 = AgyVersion::new(1, 5, 26);
        assert!(v26.supports_single_process_http_mcp());
        assert!(!v26.supports_login_status());

        let v28 = AgyVersion::new(1, 5, 28);
        assert!(v28.supports_single_process_http_mcp());
        assert!(v28.supports_multimodal_audio_pdf());
        assert!(v28.supports_login_status());
    }

    #[test]
    fn extracts_prefix_and_avoids_duplicate_flags() {
        let wrapped = vec![
            "run".to_string(),
            "agy.cmd".to_string(),
            "acp".to_string(),
            "--verbose".to_string(),
        ];
        assert_eq!(cli_prefix_args(&wrapped), &["run", "agy.cmd"]);
        assert_eq!(
            cli_prefix_args(&["-u".to_string(), "fake.py".to_string()]),
            &["-u", "fake.py"]
        );

        let built = build_spawn_args(&["acp".to_string()], true, "pled", Path::new("/tmp/ws"));
        assert!(built.contains(&"--process-per-session".to_string()));
        assert!(built.windows(2).any(|w| w == ["--cli_dir_name", "pled"]));
        assert!(built.contains(&"--include-default-customizations=false".to_string()));

        let omitted_dir = build_spawn_args(&["acp".to_string()], false, "", Path::new("/tmp/ws"));
        assert!(!omitted_dir.contains(&"--process-per-session".to_string()));
        assert!(!omitted_dir.contains(&"--cli_dir_name".to_string()));
    }
}
