//! Parsers for `git log` (`--oneline` and default format) and `git diff` file splitting.

use super::super::ansi::contains_truncation_marker;
use super::{GitCommitItem, GitDiffFile, GitDiffView, GitLogView};

/// Parses ANSI-stripped `git log` (`--oneline` or default multiline format) into [`GitLogView`].
pub fn parse_git_log(output: &str) -> Option<GitLogView> {
    if output.lines().any(|l| l.starts_with("commit ")) {
        parse_git_log_default(output)
    } else {
        parse_git_log_oneline(output)
    }
}

fn parse_git_log_oneline(output: &str) -> Option<GitLogView> {
    let mut commits = Vec::new();
    let mut truncated = contains_truncation_marker(output);

    for raw in output.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if contains_truncation_marker(trimmed) || trimmed == "…" {
            truncated = true;
            continue;
        }
        let Some((hash, rest)) = trimmed.split_once(' ') else {
            continue;
        };
        if !is_git_hash(hash) {
            continue;
        }
        let (refs, subject) = split_refs_and_subject(rest.trim());
        commits.push(GitCommitItem {
            hash: hash.to_owned(),
            subject,
            refs,
            author: None,
            date: None,
        });
    }

    (!commits.is_empty()).then_some(GitLogView { commits, truncated })
}

fn parse_git_log_default(output: &str) -> Option<GitLogView> {
    let mut commits = Vec::new();
    let mut current: Option<GitCommitItem> = None;
    let mut in_body = false;
    let mut truncated = contains_truncation_marker(output);

    for raw in output.lines() {
        if let Some(after_commit) = raw.strip_prefix("commit ") {
            if let Some(prev) = current.take() {
                commits.push(prev);
            }
            in_body = false;
            let trimmed = after_commit.trim();
            let (hash_raw, refs) = match trimmed.split_once(" (") {
                Some((h, r)) => (h.trim(), parse_ref_list(r.trim_end_matches(')'))),
                None => (trimmed, Vec::new()),
            };
            let short_hash = if hash_raw.len() > 12 {
                hash_raw[..7].to_owned()
            } else {
                hash_raw.to_owned()
            };
            if is_git_hash(hash_raw) {
                current = Some(GitCommitItem {
                    hash: short_hash,
                    subject: String::new(),
                    refs,
                    author: None,
                    date: None,
                });
            }
            continue;
        }

        let Some(commit) = current.as_mut() else {
            continue;
        };

        if let Some(author_raw) = raw.strip_prefix("Author:") {
            commit.author = Some(clean_author_name(author_raw));
            continue;
        }
        if let Some(date_raw) = raw.strip_prefix("Date:") {
            commit.date = Some(date_raw.trim().to_owned());
            in_body = true;
            continue;
        }
        if raw.starts_with("Merge:") {
            continue;
        }

        if in_body && commit.subject.is_empty() {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                commit.subject = trimmed.to_owned();
            }
        }
    }

    if let Some(last) = current {
        if last.subject.is_empty() {
            truncated = true;
        }
        commits.push(last);
    }

    (!commits.is_empty()).then_some(GitLogView { commits, truncated })
}

fn split_refs_and_subject(rest: &str) -> (Vec<String>, String) {
    if let Some(after_open) = rest.strip_prefix('(')
        && let Some((inside, tail)) = after_open.split_once(") ")
    {
        return (parse_ref_list(inside), tail.trim().to_owned());
    }
    (Vec::new(), rest.to_owned())
}

fn parse_ref_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn clean_author_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.split_once(" <") {
        Some((name, _)) => name.trim().to_owned(),
        None => trimmed.to_owned(),
    }
}

fn is_git_hash(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Splits ANSI-stripped `git diff` output per file so each file renders via `widgets::Diff::from_unified`.
pub fn parse_git_diff(output: &str) -> Option<GitDiffView> {
    let mut files: Vec<GitDiffFile> = Vec::new();
    let mut current: Option<DiffFileBuilder> = None;

    for raw in output.lines() {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            if let Some(prev) = current.take() {
                files.push(prev.finish());
            }
            let path = parse_diff_git_path(rest);
            let mut builder = DiffFileBuilder::new(path);
            builder.patch_lines.push(raw);
            current = Some(builder);
            continue;
        }

        if current.is_none() && (raw.starts_with("--- ") || raw.starts_with("@@ ")) {
            let path = raw
                .strip_prefix("--- ")
                .map(clean_diff_header_path)
                .filter(|p| !p.is_empty() && p != "/dev/null")
                .unwrap_or_else(|| "diff".to_owned());
            current = Some(DiffFileBuilder::new(path));
        }

        if let Some(builder) = current.as_mut() {
            builder.push_line(raw);
        }
    }

    if let Some(last) = current {
        files.push(last.finish());
    }

    let has_diff_content = files
        .iter()
        .any(|f| f.is_binary || f.patch.lines().any(|l| l.starts_with("@@ ")));
    if !has_diff_content {
        return None;
    }

    Some(GitDiffView {
        files,
        truncated: contains_truncation_marker(output),
    })
}

struct DiffFileBuilder<'a> {
    path: String,
    patch_lines: Vec<&'a str>,
    is_new: bool,
    is_deleted: bool,
    is_binary: bool,
}

impl<'a> DiffFileBuilder<'a> {
    fn new(path: String) -> Self {
        Self {
            path,
            patch_lines: Vec::new(),
            is_new: false,
            is_deleted: false,
            is_binary: false,
        }
    }

    fn push_line(&mut self, line: &'a str) {
        if line.starts_with("new file mode") || line == "--- /dev/null" {
            self.is_new = true;
        } else if line.starts_with("deleted file mode") || line == "+++ /dev/null" {
            self.is_deleted = true;
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            self.is_binary = true;
        } else if let Some(p) = line.strip_prefix("+++ ") {
            let cleaned = clean_diff_header_path(p);
            if !cleaned.is_empty() && cleaned != "/dev/null" {
                self.path = cleaned;
            }
        }
        self.patch_lines.push(line);
    }

    fn finish(self) -> GitDiffFile {
        GitDiffFile {
            path: self.path,
            patch: self.patch_lines.join("\n"),
            is_new: self.is_new,
            is_deleted: self.is_deleted,
            is_binary: self.is_binary,
        }
    }
}

fn parse_diff_git_path(rest: &str) -> String {
    if let Some((_, b_part)) = rest.rsplit_once(" b/") {
        return b_part.trim().to_owned();
    }
    rest.split_whitespace()
        .last()
        .map(clean_diff_header_path)
        .unwrap_or_else(|| "diff".to_owned())
}

fn clean_diff_header_path(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("a/")
        .or_else(|| trimmed.strip_prefix("b/"))
        .unwrap_or(trimmed)
        .to_owned()
}
