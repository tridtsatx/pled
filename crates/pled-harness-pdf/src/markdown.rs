//! Markdown post-processing helpers: splitting `pdf-inspector` output by page markers,
//! rewriting `![Image: Im0](image)` markers into `[image pN#K W×H, ...]` placeholders
//! with cross-page deduplication and nearby caption detection, and line-aware truncation by characters.

use std::collections::{BTreeMap, HashSet};

use crate::images::{DocumentImages, ImageOccurrence};
use crate::limits::MAX_CAPTION_CHARS;

const PAGE_MARKER_PREFIX: &str = "<!-- Page ";
const PAGE_MARKER_SUFFIX: &str = " -->";

/// Split `pdf-inspector`'s concatenated markdown into 1-based page buckets by
/// `<!-- Page N -->` markers.
pub(crate) fn split_by_page_markers(md: &str, selected_pages: &[u32]) -> BTreeMap<u32, String> {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    let mut current_page: Option<u32> = None;

    for line in md.lines() {
        if let Some(page) = parse_page_marker(line.trim()) {
            current_page = Some(page);
            map.entry(page).or_default();
            continue;
        }
        let target = current_page.or_else(|| selected_pages.first().copied());
        if let Some(page) = target {
            let entry = map.entry(page).or_default();
            if !entry.is_empty() {
                entry.push('\n');
            }
            entry.push_str(line);
        }
    }

    for body in map.values_mut() {
        let trimmed = body.trim().to_string();
        *body = trimmed;
    }
    map
}

pub(crate) fn strip_image_markers(md: &str) -> String {
    md.lines()
        .filter(|line| parse_inspector_image_marker(line.trim()).is_none())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rewrite `![Image: Im0](image)` lines emitted by `pdf-inspector` into compact
/// `[image p3#2 640×480, caption: …]` placeholders, deduplicating cross-page repeats.
pub(crate) fn rewrite_page_markdown(
    raw_md: &str,
    page_images: &[ImageOccurrence],
    doc_images: &DocumentImages,
    already_emitted_hashes: &HashSet<[u8; 32]>,
    newly_emitted_hashes: &mut Vec<[u8; 32]>,
    listed_count: &mut usize,
) -> String {
    let lines: Vec<&str> = raw_md.lines().collect();
    let mut used = vec![false; page_images.len()];
    let mut page_seen_hashes: HashSet<[u8; 32]> = already_emitted_hashes.clone();
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len() + page_images.len());

    for (idx, &line) in lines.iter().enumerate() {
        if let Some(xobj_name) = parse_inspector_image_marker(line.trim()) {
            let matched = page_images
                .iter()
                .enumerate()
                .find(|(i, occ)| !used[*i] && occ.xobj_name == xobj_name)
                .or_else(|| page_images.iter().enumerate().find(|(i, _)| !used[*i]));
            if let Some((i, occ)) = matched {
                used[i] = true;
                if page_seen_hashes.insert(occ.content_hash) {
                    newly_emitted_hashes.push(occ.content_hash);
                    *listed_count += 1;
                    let caption = detect_nearby_caption(&lines, idx);
                    let repeats = doc_images.repeat_count(&occ.content_hash);
                    out_lines.push(format_image_placeholder(occ, repeats, caption.as_deref()));
                }
            }
            continue;
        }
        out_lines.push(line.to_string());
    }

    // Append any embedded images `lopdf` found (e.g. inside Form XObjects) that
    // `pdf-inspector` did not emit a marker for.
    for (i, occ) in page_images.iter().enumerate() {
        if used[i] {
            continue;
        }
        if page_seen_hashes.insert(occ.content_hash) {
            newly_emitted_hashes.push(occ.content_hash);
            *listed_count += 1;
            let repeats = doc_images.repeat_count(&occ.content_hash);
            if !out_lines.is_empty() && !out_lines.last().is_some_and(|l| l.is_empty()) {
                out_lines.push(String::new());
            }
            out_lines.push(format_image_placeholder(occ, repeats, None));
        }
    }

    collapse_blank_lines(&out_lines)
}

/// The longest prefix of `text` within `max_chars` characters, cut back to the last line
/// break when it ends mid-line.
pub(crate) fn truncate_on_line(text: &str, max_chars: usize) -> &str {
    let Some((end, _)) = text.char_indices().nth(max_chars) else {
        return text;
    };
    let prefix = &text[..end];
    match prefix.rfind('\n') {
        Some(nl) if nl > 0 => &prefix[..nl],
        _ => prefix,
    }
}

fn parse_page_marker(line: &str) -> Option<u32> {
    let rest = line.strip_prefix(PAGE_MARKER_PREFIX)?;
    let num = rest.strip_suffix(PAGE_MARKER_SUFFIX)?;
    num.trim().parse().ok()
}

/// Resource name inside an image marker line: `![Image: Im0](image)` from the document
/// markdown, or the bare `[Image: Im0]` that positioned-text markdown emits.
fn parse_inspector_image_marker(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix("![Image: ") {
        return rest.strip_suffix("](image)");
    }
    line.strip_prefix("[Image: ")?.strip_suffix(']')
}

fn format_image_placeholder(
    occ: &ImageOccurrence,
    repeat_pages: usize,
    caption: Option<&str>,
) -> String {
    let mut s = format!("[image {} {}×{}", occ.id, occ.width, occ.height);
    if repeat_pages >= 2 {
        s.push_str(&format!(", repeats on {repeat_pages} pages"));
    }
    if let Some(cap) = caption {
        s.push_str(&format!(", caption: {cap}"));
    }
    s.push(']');
    s
}

/// Look at the nearest non-empty line immediately after (then before) an image marker
/// for a caption-like line (e.g. "Figure 1: ...", "Fig. 2 ...", "Diagram ...").
fn detect_nearby_caption(lines: &[&str], marker_idx: usize) -> Option<String> {
    let after = lines
        .iter()
        .skip(marker_idx + 1)
        .map(|l| l.trim())
        .take(3)
        .find(|l| !l.is_empty() && parse_inspector_image_marker(l).is_none());
    if let Some(candidate) = after
        && let Some(clean) = extract_caption_text(candidate)
    {
        return Some(clean);
    }

    let before = lines[..marker_idx]
        .iter()
        .rev()
        .map(|l| l.trim())
        .take(3)
        .find(|l| !l.is_empty() && parse_inspector_image_marker(l).is_none());
    if let Some(candidate) = before
        && let Some(clean) = extract_caption_text(candidate)
    {
        return Some(clean);
    }
    None
}

fn extract_caption_text(line: &str) -> Option<String> {
    let stripped = line.trim_matches(|c| matches!(c, '*' | '_' | ' ' | '\t'));
    let lower = stripped.to_lowercase();
    const PREFIXES: &[&str] = &[
        "figure ",
        "figure:",
        "fig.",
        "fig ",
        "diagram ",
        "chart ",
        "image ",
        "photo ",
        "exhibit ",
        "plate ",
        "map ",
        "graph ",
        "illustration ",
        "рис.",
        "рисунок ",
        "схема ",
        "график ",
        "фото ",
    ];
    if !PREFIXES.iter().any(|prefix| lower.starts_with(prefix)) {
        return None;
    }
    let clean: String = stripped
        .replace(['[', ']'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if clean.is_empty() {
        return None;
    }
    let mut out: String = clean.chars().take(MAX_CAPTION_CHARS).collect();
    if clean.chars().count() > MAX_CAPTION_CHARS {
        out.push('…');
    }
    Some(out)
}

fn collapse_blank_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut prev_blank = true;
    for line in lines {
        let blank = line.trim().is_empty();
        if blank && prev_blank {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
        prev_blank = blank;
    }
    out.trim().to_string()
}
