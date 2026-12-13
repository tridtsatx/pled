//! Commands handed to another program (the runner table): rated by the inner
//! command where the runner's grammar is modelled, at least `Confirm` where
//! it is not.

use super::{Assessor, MAX_OPAQUE_STARTS, Via, confirm};
use crate::RiskFinding;
use crate::handover::Handed;
use crate::runners;
use crate::tokenize::Token;

impl Assessor<'_> {
    /// A command handed to another program ([`runners::handover`]): rated by
    /// the inner command where the runner's grammar is modelled, else at least
    /// `Confirm`, with every word tried as that command so a destructive one
    /// still raises the rating. Inner argvs are not recorded: the line is
    /// already opaque to permission rules, and a guessed split must not match
    /// a deny rule.
    pub(super) fn handed_over(
        &mut self,
        name: &str,
        words: &[Token],
        receives_pipe: bool,
        via: Via<'_>,
        depth: usize,
    ) {
        let args: Vec<&str> = words[1..].iter().map(|w| w.text.as_str()).collect();
        let Some(handed) = runners::handover(name, &args) else {
            return;
        };
        self.suppress += 1;
        let mut unreadable = false;
        for item in handed {
            match item {
                Handed::Argv(inner) => {
                    let inner: Vec<Token> = inner.into_iter().map(Token::word).collect();
                    self.words(&inner, receives_pipe, via, depth);
                }
                Handed::Script { source, fed } => {
                    let via = Via {
                        fed_by: if fed { Some(name) } else { via.fed_by },
                        ..via
                    };
                    self.script_via(&source, via, receives_pipe, depth + 1);
                }
                Handed::Unreadable => unreadable = true,
            }
        }
        if unreadable {
            self.unreadable(handed_over_finding(name));
            let rest = &words[1..];
            let appended = Via {
                appended: true,
                ..via
            };
            for start in (0..rest.len()).take(MAX_OPAQUE_STARTS) {
                if !rest[start].is_flag() {
                    self.words(&rest[start..], false, appended, depth);
                }
            }
            self.guessed_scripts(rest, appended, depth);
        }
        self.suppress -= 1;
    }

    /// A runner whose grammar is not modelled may run any of its words that
    /// reads like a command line (`tmux new 'cmd'`, `flock F -c 'cmd'`,
    /// `parallel ::: 'cmd'`): each is assessed, as a guess, so it only raises
    /// the rating and records no argv; the line is opaque.
    pub(super) fn guessed_scripts(&mut self, words: &[Token], via: Via<'_>, depth: usize) {
        for word in words.iter().take(MAX_OPAQUE_STARTS) {
            if word.text.contains(char::is_whitespace) {
                self.opaque = true;
                self.suppress += 1;
                self.script_via(&word.text, via, false, depth + 1);
                self.suppress -= 1;
            }
        }
    }
}

/// The floor for a runner whose command is not on the line or not modelled.
pub(super) fn handed_over_finding(name: &str) -> RiskFinding {
    confirm(format!(
        "`{name}` runs a command handed to it that cannot be checked statically"
    ))
}
