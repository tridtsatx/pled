//! Parser for `git status` (long, `-s`/`-sb`, `--porcelain=v1`, `--porcelain=v2`).

use super::super::ansi::contains_truncation_marker;
use super::{GitPathStatus, GitStatusEntry, GitStatusView};

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusSection {
    None,
    Staged,
    Unstaged,
    Untracked,
}

/// Parses ANSI-stripped `git status` output (standard, `-s`/`-sb`, or `--porcelain`).
pub fn parse_git_status(output: &str) -> Option<GitStatusView> {
    let lines: Vec<&str> = output.lines().collect();
    if lines.is_empty() {
        return None;
    }

    if lines.iter().any(|l| l.starts_with("# branch.")) {
        return parse_git_status_porcelain_v2(output, &lines);
    }
    if lines
        .iter()
        .any(|l| l.starts_with("## ") || is_short_status_line(l))
        && !lines
            .iter()
            .any(|l| l.starts_with("On branch ") || l.starts_with("HEAD detached"))
    {
        return parse_git_status_short(output, &lines);
    }

    parse_git_status_long(output, &lines)
}

fn parse_git_status_long(output: &str, lines: &[&str]) -> Option<GitStatusView> {
    let mut branch: Option<String> = None;
    let mut upstream: Option<String> = None;
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut section = StatusSection::None;
    let mut saw_diverged = false;
    let mut saw_signal = false;

    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(b) = trimmed.strip_prefix("On branch ") {
            branch = Some(b.trim().to_owned());
            saw_signal = true;
            continue;
        }
        if let Some(b) = trimmed.strip_prefix("HEAD detached at ") {
            let rev = b.trim();
            branch = Some(format!("HEAD ({rev})"));
            saw_signal = true;
            continue;
        }
        if trimmed.starts_with("Not currently on any branch") {
            branch = Some("HEAD (detached)".to_owned());
            saw_signal = true;
            continue;
        }
        if let Some((up, a, b, div)) = parse_branch_relation(trimmed) {
            upstream = up.or(upstream);
            ahead = a;
            behind = b;
            saw_diverged = div;
            saw_signal = true;
            continue;
        }
        if saw_diverged && let Some((a, b)) = parse_diverged_counts(trimmed) {
            ahead = a;
            behind = b;
            saw_diverged = false;
            continue;
        }

        if trimmed.starts_with("Changes to be committed:") {
            section = StatusSection::Staged;
            saw_signal = true;
            continue;
        }
        if trimmed.starts_with("Changes not staged for commit:")
            || trimmed.starts_with("Unmerged paths:")
        {
            section = StatusSection::Unstaged;
            saw_signal = true;
            continue;
        }
        if trimmed.starts_with("Untracked files:") {
            section = StatusSection::Untracked;
            saw_signal = true;
            continue;
        }
        if trimmed.starts_with("nothing to commit")
            || trimmed.starts_with("no changes added to commit")
            || trimmed.starts_with("nothing added to commit")
        {
            saw_signal = true;
            section = StatusSection::None;
            continue;
        }
        if trimmed.starts_with("(use \"git ") || trimmed.starts_with("(fix conflicts") {
            continue;
        }

        match section {
            StatusSection::Staged => {
                if let Some(entry) = parse_long_status_entry(trimmed) {
                    staged.push(entry);
                }
            }
            StatusSection::Unstaged => {
                if let Some(entry) = parse_long_status_entry(trimmed) {
                    unstaged.push(entry);
                }
            }
            StatusSection::Untracked => {
                if !trimmed.starts_with('(') {
                    untracked.push(GitStatusEntry {
                        status: GitPathStatus::Untracked,
                        path: trimmed.to_owned(),
                    });
                }
            }
            StatusSection::None => {}
        }
    }

    if !saw_signal {
        return None;
    }

    Some(GitStatusView {
        branch: branch.unwrap_or_else(|| "HEAD".to_owned()),
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        truncated: contains_truncation_marker(output),
    })
}

fn parse_git_status_short(output: &str, lines: &[&str]) -> Option<GitStatusView> {
    let mut branch = "HEAD".to_owned();
    let mut upstream = None;
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut saw_signal = false;

    for raw in lines {
        if let Some(rest) = raw.strip_prefix("## ") {
            saw_signal = true;
            let (b, u, a, b_cnt) = parse_short_branch_header(rest);
            branch = b;
            upstream = u;
            ahead = a;
            behind = b_cnt;
            continue;
        }
        if raw.len() >= 3 {
            let bytes = raw.as_bytes();
            let x = bytes[0] as char;
            let y = bytes[1] as char;
            if bytes[2] == b' ' {
                let path = raw[3..].trim().to_owned();
                if x == '?' && y == '?' {
                    saw_signal = true;
                    untracked.push(GitStatusEntry {
                        status: GitPathStatus::Untracked,
                        path,
                    });
                    continue;
                }
                if let Some(st) = char_to_git_status(x) {
                    saw_signal = true;
                    staged.push(GitStatusEntry {
                        status: st,
                        path: path.clone(),
                    });
                }
                if let Some(st) = char_to_git_status(y) {
                    saw_signal = true;
                    unstaged.push(GitStatusEntry { status: st, path });
                }
            }
        }
    }

    saw_signal.then_some(GitStatusView {
        branch,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        truncated: contains_truncation_marker(output),
    })
}

fn parse_git_status_porcelain_v2(output: &str, lines: &[&str]) -> Option<GitStatusView> {
    let mut branch = "HEAD".to_owned();
    let mut upstream = None;
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();

    for raw in lines {
        if let Some(b) = raw.strip_prefix("# branch.head ") {
            branch = b.trim().to_owned();
        } else if let Some(u) = raw.strip_prefix("# branch.upstream ") {
            upstream = Some(u.trim().to_owned());
        } else if let Some(ab) = raw.strip_prefix("# branch.ab ") {
            for tok in ab.split_whitespace() {
                if let Some(a) = tok.strip_prefix('+') {
                    ahead = a.parse::<usize>().unwrap_or(0);
                } else if let Some(b) = tok.strip_prefix('-') {
                    behind = b.parse::<usize>().unwrap_or(0);
                }
            }
        } else if let Some(path) = raw.strip_prefix("? ") {
            untracked.push(GitStatusEntry {
                status: GitPathStatus::Untracked,
                path: path.trim().to_owned(),
            });
        } else if raw.starts_with("1 ") || raw.starts_with("2 ") {
            let parts: Vec<&str> = raw.split_whitespace().collect();
            if let Some(xy) = parts.get(1)
                && xy.len() >= 2
                && let Some(path) = parts.last()
            {
                let x = xy.as_bytes()[0] as char;
                let y = xy.as_bytes()[1] as char;
                let path_str = (*path).split('\t').next().unwrap_or(path).to_owned();
                if let Some(st) = char_to_git_status(x) {
                    staged.push(GitStatusEntry {
                        status: st,
                        path: path_str.clone(),
                    });
                }
                if let Some(st) = char_to_git_status(y) {
                    unstaged.push(GitStatusEntry {
                        status: st,
                        path: path_str,
                    });
                }
            }
        }
    }

    Some(GitStatusView {
        branch,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        truncated: contains_truncation_marker(output),
    })
}

fn parse_branch_relation(trimmed: &str) -> Option<(Option<String>, usize, usize, bool)> {
    if !trimmed.starts_with("Your branch ") {
        return None;
    }
    let upstream = trimmed
        .split('\'')
        .nth(1)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    if trimmed.contains("up to date") {
        return Some((upstream, 0, 0, false));
    }
    if let Some((_, after)) = trimmed.split_once("ahead of ") {
        let ahead = after
            .split_once(" by ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        return Some((upstream, ahead, 0, false));
    }
    if let Some((_, after)) = trimmed.split_once("behind ") {
        let behind = after
            .split_once(" by ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        return Some((upstream, 0, behind, false));
    }
    if trimmed.contains("have diverged") {
        return Some((upstream, 0, 0, true));
    }
    None
}

fn parse_diverged_counts(trimmed: &str) -> Option<(usize, usize)> {
    let rest = trimmed.strip_prefix("and have ")?;
    let mut nums = rest
        .split_whitespace()
        .filter_map(|w| w.parse::<usize>().ok());
    let ahead = nums.next()?;
    let behind = nums.next()?;
    Some((ahead, behind))
}

fn parse_long_status_entry(trimmed: &str) -> Option<GitStatusEntry> {
    let (kind_raw, path_raw) = trimmed.split_once(':')?;
    let status = match kind_raw.trim() {
        "modified" => GitPathStatus::Modified,
        "new file" => GitPathStatus::Added,
        "deleted" => GitPathStatus::Deleted,
        "renamed" => GitPathStatus::Renamed,
        "copied" => GitPathStatus::Copied,
        "typechange" => GitPathStatus::TypeChanged,
        "both modified" | "both added" | "deleted by us" | "deleted by them" => {
            GitPathStatus::Unmerged
        }
        _ => return None,
    };
    let path = path_raw.trim().to_owned();
    (!path.is_empty()).then_some(GitStatusEntry { status, path })
}

fn parse_short_branch_header(rest: &str) -> (String, Option<String>, usize, usize) {
    let rest = rest.trim();
    let rest = rest.strip_prefix("No commits yet on ").unwrap_or(rest);
    let (head_part, bracket) = match rest.split_once(" [") {
        Some((h, b)) => (h.trim(), Some(b.trim_end_matches(']'))),
        None => (rest, None),
    };
    let (branch, upstream) = match head_part.split_once("...") {
        Some((b, u)) => (b.trim().to_owned(), Some(u.trim().to_owned())),
        None => (head_part.to_owned(), None),
    };
    let mut ahead = 0usize;
    let mut behind = 0usize;
    if let Some(b) = bracket {
        for part in b.split(',') {
            let p = part.trim();
            if let Some(n) = p.strip_prefix("ahead ") {
                ahead = n.trim().parse::<usize>().unwrap_or(0);
            } else if let Some(n) = p.strip_prefix("behind ") {
                behind = n.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    (branch, upstream, ahead, behind)
}

fn is_short_status_line(line: &str) -> bool {
    let b = line.as_bytes();
    b.len() >= 4
        && b[2] == b' '
        && matches!(b[0], b' ' | b'M' | b'A' | b'D' | b'R' | b'C' | b'U' | b'?')
        && matches!(b[1], b' ' | b'M' | b'D' | b'U' | b'?')
}

fn char_to_git_status(ch: char) -> Option<GitPathStatus> {
    match ch {
        'M' => Some(GitPathStatus::Modified),
        'A' => Some(GitPathStatus::Added),
        'D' => Some(GitPathStatus::Deleted),
        'R' => Some(GitPathStatus::Renamed),
        'C' => Some(GitPathStatus::Copied),
        'T' => Some(GitPathStatus::TypeChanged),
        'U' => Some(GitPathStatus::Unmerged),
        '?' => Some(GitPathStatus::Untracked),
        _ => None,
    }
}
