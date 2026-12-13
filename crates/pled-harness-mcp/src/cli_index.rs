//! The cli-mode index: one line per server in the system prompt, so the model
//! knows which servers exist without paying for their schemas. Built from the
//! schema cache once per prompt generation. Later changes are announced in
//! history without rewriting the system prompt.
//!
//! Caps: at most [`MAX_INDEX_SERVERS`] lines of at most [`INDEX_LINE_CHARS`]
//! chars, [`MAX_INDEX_CHARS`] in total; the rest is named by a count.

#[cfg(test)]
#[path = "cli_index_tests.rs"]
mod cli_index_tests;

pub const MAX_INDEX_SERVERS: usize = 16;
pub const INDEX_LINE_CHARS: usize = 160;
pub const MAX_INDEX_CHARS: usize = 2400;

/// A server used through `pled mcp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliServer {
    pub name: String,
    /// One line; empty when the server declares none and no tools are known.
    pub description: String,
    /// `None` until the server's schema has been listed once.
    pub tools: Option<usize>,
}

const INTRO: &str = "Their tools have no schemas here; use them through `bash`: `pled mcp describe <server> [<tool>]`, then `pled mcp call <server> <tool> --json '{...}'` (longer arguments: JSON on stdin through a quoted heredoc). `read` `pled://docs/mcp` has the rules.\n";

/// The section body (no heading), or `None` when no server is in cli mode.
pub fn render_index(servers: &[CliServer]) -> Option<String> {
    render(servers, INTRO, "; `pled mcp list` names them all.")
}

/// No shell in this request: name the affected servers without suggesting
/// commands the model cannot run.
pub fn render_unavailable(servers: &[CliServer]) -> Option<String> {
    render(servers, "Tools unavailable: `bash` is disabled.\n", "")
}

fn render(servers: &[CliServer], intro: &str, hint: &str) -> Option<String> {
    if servers.is_empty() {
        return None;
    }
    let mut out = String::from(intro);
    for (listed, server) in servers.iter().enumerate() {
        let line = format!("{}\n", index_line(server));
        if listed == MAX_INDEX_SERVERS
            || out.chars().count() + line.chars().count() > MAX_INDEX_CHARS
        {
            let rest = servers.len() - listed;
            out.push_str(&format!("- ... and {rest} more{hint}\n"));
            break;
        }
        out.push_str(&line);
    }
    Some(out)
}

fn index_line(server: &CliServer) -> String {
    let count = match server.tools {
        Some(1) => " (1 tool)".to_string(),
        Some(n) => format!(" ({n} tools)"),
        None => String::new(),
    };
    let head = format!("- {}{count}", server.name);
    let description = one_line(&server.description, INDEX_LINE_CHARS);
    if description.is_empty() {
        return cut(&head, INDEX_LINE_CHARS);
    }
    cut(&format!("{head}: {description}"), INDEX_LINE_CHARS)
}

/// A description a server did not give: its tool names, as many as fit.
pub fn tool_digest(names: &[&str]) -> String {
    const DIGEST_CHARS: usize = 100;
    let mut out = String::from("tools: ");
    for (i, name) in names.iter().enumerate() {
        let sep = if i == 0 { "" } else { ", " };
        if out.chars().count() + sep.len() + name.chars().count() > DIGEST_CHARS {
            out.push_str(", ...");
            return out;
        }
        out.push_str(sep);
        out.push_str(name);
    }
    out
}

/// First paragraph on one line, cut at the first sentence end, at most `cap` chars.
pub fn one_line(text: &str, cap: usize) -> String {
    let paragraph = text
        .split("\n\n")
        .find(|p| !p.trim().is_empty())
        .unwrap_or("");
    let line = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = line
        .match_indices(". ")
        .map(|(i, _)| i)
        .find(|&i| !line[..i].ends_with("e.g") && !line[..i].ends_with("i.e"));
    let sentence = match end {
        Some(end) => &line[..=end],
        None => line.as_str(),
    };
    cut(sentence, cap)
}

/// `text` limited to `cap` chars, ending in `...` when it was cut.
pub(crate) fn cut(text: &str, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text.to_string();
    }
    let head: String = text.chars().take(cap.saturating_sub(3)).collect();
    format!("{}...", head.trim_end())
}
