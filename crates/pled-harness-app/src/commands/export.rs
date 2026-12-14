//! `/export [path]`: the loaded transcript as markdown.
//!
//! No path → `~/pled-<session>.md`. `~` expands to `$HOME`; a relative path
//! is resolved against the session's cwd, not the client process's.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{AgentMessageDirection, AgentReply, TranscriptKind};

use crate::action::Action;
use crate::state::ClientState;
use crate::state::transcript::{
    BackgroundKind, BackgroundOutcome, Cell, CellKind, TranscriptRender,
};

#[cfg(test)]
#[path = "export_tests.rs"]
mod export_tests;

pub fn run<T: TranscriptRender, D>(state: &mut ClientState<T, D>, arg: &str) -> Vec<Action> {
    let session = state
        .meta
        .as_ref()
        .map(|m| m.id.to_string())
        .unwrap_or_else(|| "current".to_string());
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = resolve_path(arg, &session, &state.cwd(), home.as_deref());
    let md = markdown(state.transcript.cells.iter());
    let items = state
        .transcript
        .cells
        .iter()
        .filter(|c| !matches!(c.kind, CellKind::Gap))
        .count();
    let path_display = path.display();
    match std::fs::write(&path, md) {
        Ok(()) if state.transcript.has_more_history => state.push_notice_with_level(
            ToastLevel::Success,
            t!(
                "app-cmd-export-partial",
                count = items,
                path = path_display.to_string()
            ),
        ),
        Ok(()) => state.push_notice_with_level(
            ToastLevel::Success,
            t!(
                "app-cmd-export-ok",
                count = items,
                path = path_display.to_string()
            ),
        ),
        Err(e) => state.push_notice_with_level(
            ToastLevel::Error,
            t!(
                "app-cmd-export-failed",
                path = path_display.to_string(),
                error = e.to_string()
            ),
        ),
    }
    vec![]
}

/// Where `/export <arg>` writes. `home` is `None` when `$HOME` is unset; the
/// session cwd stands in for it then.
fn resolve_path(arg: &str, session: &str, cwd: &Path, home: Option<&Path>) -> PathBuf {
    let home = home.unwrap_or(cwd);
    if arg.is_empty() || arg == "~" {
        return home.join(format!("pled-{session}.md"));
    }
    if let Some(rest) = arg.strip_prefix("~/") {
        return home.join(rest);
    }
    cwd.join(arg)
}

fn markdown<'a>(cells: impl Iterator<Item = &'a Cell>) -> String {
    let mut md = String::new();
    for cell in cells {
        // `write!` into a `String` cannot fail.
        let _ = match &cell.kind {
            CellKind::Gap => Ok(()),
            CellKind::BackgroundResult(result) => {
                let line = match (result.kind, result.outcome) {
                    (BackgroundKind::Task, BackgroundOutcome::Completed) => {
                        t!("app-export-bg-task-completed", label = &result.label)
                    }
                    (BackgroundKind::Task, BackgroundOutcome::Failed) => {
                        t!("app-export-bg-task-failed", label = &result.label)
                    }
                    (BackgroundKind::Task, BackgroundOutcome::Killed) => {
                        t!("app-export-bg-task-killed", label = &result.label)
                    }
                    (BackgroundKind::Agent, BackgroundOutcome::Completed) => {
                        t!("app-export-bg-agent-completed", label = &result.label)
                    }
                    (BackgroundKind::Agent, BackgroundOutcome::Failed) => {
                        t!("app-export-bg-agent-failed", label = &result.label)
                    }
                    (BackgroundKind::Agent, BackgroundOutcome::Killed) => {
                        t!("app-export-bg-agent-killed", label = &result.label)
                    }
                };
                writeln!(md, "*{line}*\n")
            }
            CellKind::WarnBlock(text) => {
                write!(md, "*{}*\n\n", t!("app-export-warning", text = text))
            }
            CellKind::Item(kind) => item(&mut md, kind),
        };
    }
    md
}

fn item(md: &mut String, kind: &TranscriptKind) -> std::fmt::Result {
    match kind {
        TranscriptKind::User { text } => {
            write!(md, "### {}\n\n{text}\n\n", t!("app-export-user"))
        }
        TranscriptKind::Images { images } => {
            write!(
                md,
                "*{}*\n\n",
                t!("app-export-images", count = images.len())
            )
        }
        TranscriptKind::Files { files } => {
            let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
            write!(
                md,
                "*{}*\n\n",
                t!("app-export-files", names = names.join(", "))
            )
        }
        TranscriptKind::Assistant { text, .. } => {
            write!(md, "### {}\n\n{text}\n\n", t!("app-export-assistant"))
        }
        TranscriptKind::Reasoning { text, .. } => {
            writeln!(md, "### {}\n", t!("app-export-reasoning"))?;
            for line in text.lines() {
                writeln!(md, "> {line}")?;
            }
            md.push('\n');
            Ok(())
        }
        TranscriptKind::ToolCall {
            name,
            title,
            preview,
            ..
        } => {
            write!(
                md,
                "*{}*\n\n",
                t!("app-export-tool", name = name, title = title)
            )?;
            fenced(md, preview)
        }
        TranscriptKind::Notice { level, text } => {
            let line = match level {
                ToastLevel::Info => t!("app-export-notice-info", text = text),
                ToastLevel::Success => t!("app-export-notice-success", text = text),
                ToastLevel::Warn => t!("app-export-notice-warn", text = text),
                ToastLevel::Error => t!("app-export-notice-error", text = text),
            };
            write!(md, "*{line}*\n\n")
        }
        TranscriptKind::Permission(req) => {
            write!(
                md,
                "*{}*\n\n",
                t!("app-export-permission", title = &req.title)
            )
        }
        TranscriptKind::Question { question, answer } => {
            write!(
                md,
                "### {}\n\n{}\n\n",
                t!("app-export-question"),
                question.question
            )?;
            match answer {
                Some(answer) => write!(
                    md,
                    "**{}** {}\n\n",
                    t!("app-export-answer-label"),
                    answer.render(question)
                ),
                None => Ok(()),
            }
        }
        TranscriptKind::BashCommand {
            command,
            output,
            exit_code,
            truncated,
        } => {
            let code = exit_code
                .map(|c| format!(" ({})", t!("app-export-exit-code", code = c)))
                .unwrap_or_default();
            write!(md, "### Bash: {command}{code}\n\n")?;
            fenced(md, output)?;
            if *truncated {
                writeln!(md, "*({})*\n", t!("app-export-output-truncated"))?;
            }
            Ok(())
        }
        TranscriptKind::AgentMessage {
            subagent_name,
            direction,
            text,
            reply,
            ..
        } => {
            match direction {
                AgentMessageDirection::ToSubagent => write!(
                    md,
                    "*{}*\n\n{text}\n\n",
                    t!("app-export-agent-to", name = subagent_name)
                )?,
                AgentMessageDirection::Question => write!(
                    md,
                    "*{}*\n\n{text}\n\n",
                    t!("app-export-agent-asks", name = subagent_name)
                )?,
            }
            match reply {
                Some(AgentReply::Answered { text }) => {
                    write!(md, "**{}** {text}\n\n", t!("app-export-answer-label"))
                }
                Some(AgentReply::Unanswered) => {
                    write!(md, "*{}*\n\n", t!("app-export-agent-no-answer"))
                }
                Some(AgentReply::Failed) => {
                    write!(md, "*{}*\n\n", t!("app-export-agent-failed"))
                }
                Some(AgentReply::Cancelled) => {
                    write!(md, "*{}*\n\n", t!("app-export-agent-cancelled"))
                }
                None => Ok(()),
            }
        }
    }
}

fn fenced(md: &mut String, body: &str) -> std::fmt::Result {
    if body.is_empty() {
        return Ok(());
    }
    write!(md, "```\n{}\n```\n\n", body.trim_end_matches('\n'))
}
