//! The `bash` tool's risk rules, applied again inside the shell to each command once its
//! words are expanded, and to each file a redirection opens: `rm -rf "$dir"` is judged
//! with the directory `$dir` names, not as "a computed target".
//!
//! The tool clears a call at a risk level (by the permission matrix, a rule, or the user's
//! answer) and passes it as the ceiling (`pled_harness_types::shell_worker`). A command or
//! redirection that rates above it does not run: the shell reports it as `bash: rm: denied
//! by policy: <reason>` (status 126, 1 for a redirection) and the script goes on as after a
//! failed command. The shell never asks the user; a call that needs asking is the tool's.
//!
//! ponytail: judged in the shell's current directory, as the static gate judges in the
//! task's, so `cd .. && rm -rf proj` reads as "inside the working directory" to both; a
//! project root that follows `cd` would need the tool to pass it as well.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use brush_core::extensions::{CommandPolicy, PolicyCommand, PolicyDenial, PolicyRedirect};
use pled_harness_risk::{Platform, RiskLevel};

use crate::utils::quote;

#[cfg(test)]
#[path = "policy_tests.rs"]
mod policy_tests;

/// Allows everything until given a ceiling.
#[derive(Clone, Default)]
pub(crate) struct RiskPolicy(Option<Arc<Ceiling>>);

struct Ceiling {
    level: RiskLevel,
    /// What `~` and "home" mean to the rules.
    home: PathBuf,
}

impl RiskPolicy {
    /// Denies what rates above `level`, with `home` as the user's home directory.
    pub(crate) fn new(level: RiskLevel, home: PathBuf) -> Self {
        Self(Some(Arc::new(Ceiling { level, home })))
    }

    /// The home directory the static gate uses: `HOME`, else `USERPROFILE`.
    pub(crate) fn home() -> PathBuf {
        ["HOME", "USERPROFILE"]
            .into_iter()
            .filter_map(std::env::var_os)
            .find(|home| !home.is_empty())
            .map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }
}

impl Ceiling {
    /// Rates the command line `line` run in `cwd`.
    fn judge(&self, line: &str, cwd: &Path) -> Result<(), PolicyDenial> {
        let assessment = pled_harness_risk::classify_on(Platform::host(), line, cwd, &self.home);
        if assessment.level <= self.level {
            return Ok(());
        }
        let reason = match assessment.findings.iter().max_by_key(|f| f.level) {
            Some(finding) => match &finding.target {
                Some(target) => format!("{} ({target})", finding.reason),
                None => finding.reason.clone(),
            },
            None => "riskier than this call was cleared for".to_string(),
        };
        Err(PolicyDenial::new(reason))
    }
}

impl CommandPolicy for RiskPolicy {
    fn check_command(&self, command: &PolicyCommand<'_>) -> Result<(), PolicyDenial> {
        let Some(ceiling) = &self.0 else {
            return Ok(());
        };
        let words: Vec<String> = command
            .args
            .iter()
            .map(|arg| shell_word(&arg.to_string()))
            .collect();
        ceiling.judge(&words.join(" "), command.working_dir)
    }

    fn check_redirect(&self, redirect: &PolicyRedirect<'_>) -> Result<(), PolicyDenial> {
        let Some(ceiling) = &self.0 else {
            return Ok(());
        };
        // Judged as the smallest command with that redirection.
        let path = shell_word(&redirect.path.to_string_lossy());
        let line = match (redirect.writes, redirect.truncates) {
            (false, _) => format!("cat < {path}"),
            (true, true) => format!("true > {path}"),
            (true, false) => format!("true >> {path}"),
        };
        ceiling.judge(&line, redirect.working_dir)
    }
}

/// `word` as the rules read it back: bare when nothing in it is special to the shell (so
/// `rm` reads as the program it names), else single-quoted.
fn shell_word(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=@%+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_string()
    } else {
        quote(word)
    }
}
