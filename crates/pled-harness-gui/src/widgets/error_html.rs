//! HTML error-page detection and tag/entity stripping for [`super::error_text`].

use super::error_text::ERROR_DETAILS_MAX_BYTES;

/// Returns `true` when `raw` looks like an HTML document/fragment rather than plain error text
/// containing placeholder angle brackets such as `<server>`.
pub(super) fn looks_like_html(raw: &str) -> bool {
    if !raw.contains('<') || !raw.contains('>') {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "<!doctype",
        "<html",
        "</html",
        "<head",
        "</head",
        "<body",
        "</body",
        "<script",
        "</script",
        "<style",
        "</style",
        "<title",
        "</title",
        "<div",
        "</div",
        "<p>",
        "<p ",
        "</p>",
        "<br",
        "<hr",
        "<h1",
        "<h2",
        "<h3",
        "<h4",
        "<span",
        "<meta",
        "<link",
        "<table",
        "<ul",
        "<ol",
        "<li",
        "<!--",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

/// Strips HTML comments, `<script>`/`<style>`/`<noscript>`/`<svg>` blocks, and HTML tags,
/// inserting clean separators at block boundaries and decoding common HTML entities.
pub(super) fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(ERROR_DETAILS_MAX_BYTES + 256));
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // HTML comment: `<!-- ... -->`
            if raw[i..].starts_with("<!--") {
                if let Some(end) = raw[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    push_separator(&mut out, false);
                    continue;
                }
                break;
            }
            // Locate closing `>` of this tag.
            let Some(rel_end) = raw[i + 1..].find('>') else {
                break;
            };
            let tag_inner = raw[i + 1..i + 1 + rel_end].trim();
            let tag_name = extract_tag_name(tag_inner);
            i += rel_end + 2;

            // Drop the entire body of noise tags (`script`, `style`, `noscript`, `svg`).
            if matches!(tag_name.as_str(), "script" | "style" | "noscript" | "svg")
                && !tag_inner.starts_with('/')
                && !tag_inner.ends_with('/')
            {
                if let Some(close_end) = find_closing_tag(&raw[i..], &tag_name) {
                    i += close_end;
                } else {
                    break;
                }
                push_separator(&mut out, false);
                continue;
            }

            let sentence_break = matches!(
                tag_name.as_str(),
                "title"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "p"
                    | "div"
                    | "li"
                    | "tr"
                    | "hr"
                    | "br"
            );
            push_separator(&mut out, sentence_break);
        } else {
            let next_lt = raw[i..].find('<').map_or(raw.len(), |off| i + off);
            decode_html_entities_into(&raw[i..next_lt], &mut out);
            i = next_lt;
        }
    }

    out
}

fn extract_tag_name(tag_inner: &str) -> String {
    let trimmed = tag_inner.trim_start_matches('/').trim_start();
    trimmed
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn find_closing_tag(haystack: &str, tag_name: &str) -> Option<usize> {
    let lower = haystack.to_ascii_lowercase();
    let needle = format!("</{tag_name}");
    let mut search_from = 0usize;
    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let after = abs + needle.len();
        if let Some(gt) = lower[after..].find('>') {
            let between = lower[after..after + gt].trim();
            if between.is_empty() {
                return Some(after + gt + 1);
            }
        }
        search_from = after;
    }
    None
}

fn push_separator(out: &mut String, sentence_break: bool) {
    let trimmed_end = out.trim_end();
    if trimmed_end.is_empty() {
        return;
    }
    if sentence_break && !trimmed_end.ends_with(['.', '!', '?', ':', ';']) && !out.ends_with(". ") {
        out.truncate(trimmed_end.len());
        out.push_str(". ");
    } else if !out.ends_with(' ') {
        out.push(' ');
    }
}

fn decode_html_entities_into(segment: &str, out: &mut String) {
    let mut rest = segment;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';')
            && semi <= 10
            && let Some(decoded) = decode_entity(&after_amp[..semi])
        {
            out.push_str(decoded);
            rest = &after_amp[semi + 1..];
            continue;
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
}

fn decode_entity(entity: &str) -> Option<&'static str> {
    match entity {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" | "#39" | "#x27" | "#X27" => Some("'"),
        "nbsp" | "#160" | "#xA0" | "#xa0" => Some(" "),
        "mdash" | "#8212" => Some("—"),
        "ndash" | "#8211" => Some("–"),
        "hellip" | "#8230" => Some("…"),
        _ => None,
    }
}
