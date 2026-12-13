//! Helpers for parsing search matches (`path:line: text`) and directory listing entries.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatchLine {
    pub line_number: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFileGroup {
    pub path: String,
    pub matches: Vec<SearchMatchLine>,
}

/// Groups `path:line: content` lines (ripgrep/grep format) by file path.
pub fn parse_search_matches(output: &str) -> Option<Vec<SearchFileGroup>> {
    let mut groups: Vec<SearchFileGroup> = Vec::new();

    for raw in output.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("— ") {
            continue;
        }
        let Some((path, rest)) = trimmed.split_once(':') else {
            continue;
        };
        if path.is_empty() || path.contains(char::is_whitespace) {
            continue;
        }
        let Some((line_str, code)) = rest.split_once(':') else {
            continue;
        };
        let Ok(line_number) = line_str.trim().parse::<usize>() else {
            continue;
        };
        let entry = SearchMatchLine {
            line_number,
            text: code.trim_start().to_owned(),
        };
        if let Some(group) = groups.iter_mut().find(|g| g.path == path) {
            group.matches.push(entry);
        } else {
            groups.push(SearchFileGroup {
                path: path.to_owned(),
                matches: vec![entry],
            });
        }
    }

    (!groups.is_empty()).then_some(groups)
}

/// Parses non-empty listing entries (skipping `total <N>` headers and footnotes).
pub fn parse_list_entries(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("— ")
                && !l.starts_with("total ")
                && !l.ends_with("characters truncated ...]")
        })
        .map(|line| extract_ls_entry_name(line).to_owned())
        .collect()
}

fn extract_ls_entry_name(line: &str) -> &str {
    // Handle `ls -la` lines like `-rw-r--r-- 1 user group 123 Dec 7 19:00 file.rs`
    if (line.starts_with('-') || line.starts_with('d') || line.starts_with('l'))
        && line.len() > 10
        && line.as_bytes()[10] == b' '
    {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 9 {
            return parts[8..].first().copied().unwrap_or(line);
        }
    }
    line
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod search_tests;
