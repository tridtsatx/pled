//! Low-level markdown source scanning helpers used by [`super::source_map`] and
//! [`super::model`].

use pled_harness_render::markdown_ir::InlineRun;

use super::model::{InlineSpan, LeafKind, SourceMapping};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpanKind {
    Bold,
    Italic,
    Strikethrough,
    Link,
    Code,
}

#[derive(Clone, Debug)]
pub(crate) struct OpenSpan {
    pub(crate) kind: SpanKind,
    pub(crate) open_start: usize,
    pub(crate) content_start: usize,
    pub(crate) content_end: usize,
    pub(crate) delim_byte: u8,
    pub(crate) tick_count: usize,
    pub(crate) padded_space: bool,
    pub(crate) link_url: Option<String>,
}

enum LinkClose {
    Inline(usize),
    Reference(usize),
    None,
}

/// Collects safe `\n\n` split offsets in `source` using the same fence/table boundary rules
/// as `pled_harness_render::markdown_ir::split_stable_tail`.
pub(crate) fn safe_split_offsets(source: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut fence_open = false;
    let mut pos = 0usize;
    let bytes = source.as_bytes();

    while pos < bytes.len() {
        let line_end = next_line_end(source, pos);
        let line = source[pos..line_end].trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fence_open = !fence_open;
        }

        if line_end + 1 < bytes.len() && bytes[line_end] == b'\n' && bytes[line_end + 1] == b'\n' {
            let split_pos = line_end + 2;
            if !fence_open {
                let line_after = source[split_pos..].lines().next().map_or("", str::trim);
                if !(line.starts_with('|') && line_after.starts_with('|')) {
                    offsets.push(split_pos);
                }
            }
            pos = split_pos;
            continue;
        }

        pos = advance_past_newline(source, line_end);
    }

    offsets
}

pub(crate) fn finish_open_span(
    chunk: &str,
    base_offset: usize,
    cursor: &mut usize,
    open: OpenSpan,
    remaining_open: &mut [OpenSpan],
    inline_spans: &mut Vec<InlineSpan>,
    aligned: &mut bool,
) {
    let rest = &chunk[*cursor..];
    let close_len = match open.kind {
        SpanKind::Code => match_closing_backticks(rest, open.tick_count, open.padded_space),
        SpanKind::Bold => {
            let target = [open.delim_byte, open.delim_byte];
            rest.as_bytes().starts_with(&target).then_some(2)
        }
        SpanKind::Italic => rest
            .as_bytes()
            .first()
            .is_some_and(|&b| b == open.delim_byte)
            .then_some(1),
        SpanKind::Strikethrough => rest.starts_with("~~").then_some(2),
        SpanKind::Link => match match_inline_link_closing(rest) {
            LinkClose::Inline(len) => Some(len),
            LinkClose::Reference(len) => {
                // Reference links need IR serialization so copied markdown keeps the URL.
                *aligned = false;
                *cursor += len;
                return;
            }
            LinkClose::None => None,
        },
    };

    let close_end = if let Some(len) = close_len {
        *cursor += len;
        *cursor
    } else {
        open.content_end
    };

    for parent in remaining_open.iter_mut() {
        parent.content_end = parent.content_end.max(close_end);
    }

    if open.open_start <= open.content_start && open.content_end <= close_end {
        inline_spans.push(InlineSpan {
            range: (base_offset + open.open_start)..(base_offset + close_end),
            content: (base_offset + open.content_start)..(base_offset + open.content_end),
            is_code: open.kind == SpanKind::Code,
        });
    }
}

pub(crate) fn open_started_spans(
    chunk: &str,
    run: &InlineRun,
    gap_start: usize,
    match_start: usize,
    open_spans: &mut Vec<OpenSpan>,
) {
    let has_kind = |spans: &[OpenSpan], kind: SpanKind| spans.iter().any(|s| s.kind == kind);

    let mut want_link = run.link.is_some() && !has_kind(open_spans, SpanKind::Link);
    let mut want_strike = run.strikethrough && !has_kind(open_spans, SpanKind::Strikethrough);
    let mut want_bold = run.bold && !has_kind(open_spans, SpanKind::Bold);
    let mut want_italic = run.italic && !has_kind(open_spans, SpanKind::Italic);
    let want_code = run.code && !has_kind(open_spans, SpanKind::Code);

    if !(want_link || want_strike || want_bold || want_italic || want_code) {
        return;
    }

    let code_info = want_code
        .then(|| detect_opening_backticks(chunk, gap_start, match_start))
        .flatten();
    let outer_limit = code_info.map_or(match_start, |(tick_start, _, _)| tick_start);

    let bytes = &chunk.as_bytes()[gap_start..outer_limit];
    let mut i = 0usize;
    while i < bytes.len() {
        let abs = gap_start + i;
        if want_link && bytes[i] == b'[' {
            open_spans.push(make_open_span(
                SpanKind::Link,
                abs,
                abs + 1,
                match_start,
                b'[',
                run.link.clone(),
            ));
            want_link = false;
            i += 1;
        } else if want_strike && bytes[i..].starts_with(b"~~") {
            open_spans.push(make_open_span(
                SpanKind::Strikethrough,
                abs,
                abs + 2,
                match_start,
                b'~',
                None,
            ));
            want_strike = false;
            i += 2;
        } else if want_bold && (bytes[i..].starts_with(b"**") || bytes[i..].starts_with(b"__")) {
            open_spans.push(make_open_span(
                SpanKind::Bold,
                abs,
                abs + 2,
                match_start,
                bytes[i],
                None,
            ));
            want_bold = false;
            i += 2;
        } else if want_italic && (bytes[i] == b'*' || bytes[i] == b'_') {
            open_spans.push(make_open_span(
                SpanKind::Italic,
                abs,
                abs + 1,
                match_start,
                bytes[i],
                None,
            ));
            want_italic = false;
            i += 1;
        } else {
            i += 1;
        }
    }

    if let Some((tick_start, tick_count, padded_space)) = code_info {
        open_spans.push(OpenSpan {
            kind: SpanKind::Code,
            open_start: tick_start,
            content_start: match_start,
            content_end: match_start,
            delim_byte: b'`',
            tick_count,
            padded_space,
            link_url: None,
        });
    }
}

fn make_open_span(
    kind: SpanKind,
    open_start: usize,
    content_start: usize,
    content_end: usize,
    delim_byte: u8,
    link_url: Option<String>,
) -> OpenSpan {
    OpenSpan {
        kind,
        open_start,
        content_start,
        content_end,
        delim_byte,
        tick_count: 0,
        padded_space: false,
        link_url,
    }
}

pub(crate) fn extend_mappings(target: &mut Vec<SourceMapping>, incoming: Vec<SourceMapping>) {
    for mapping in incoming {
        if mapping.len == 0 {
            continue;
        }
        if let Some(last) = target.last_mut()
            && last.rendered_end() == mapping.rendered_start
            && last.source_end() == mapping.source_start
        {
            last.len += mapping.len;
        } else {
            target.push(mapping);
        }
    }
}

pub(crate) fn skip_block_prefix(chunk: &str, start: usize, kind: &LeafKind) -> usize {
    let line_end = next_line_end(chunk, start);
    let bytes = &chunk.as_bytes()[start..line_end];
    let mut i = 0usize;

    loop {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        if bytes.get(i) == Some(&b'>') {
            i += 1;
            if bytes.get(i) == Some(&b' ') {
                i += 1;
            }
        } else {
            break;
        }
    }

    match kind {
        LeafKind::Heading { .. } => {
            let hash_start = i;
            while i < bytes.len() && bytes[i] == b'#' {
                i += 1;
            }
            if i > hash_start && matches!(bytes.get(i), Some(b' ' | b'\t') | None) {
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
            } else {
                i = hash_start;
            }
        }
        LeafKind::ListItem { ordered, .. } => {
            if *ordered {
                let digit_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i > digit_start
                    && matches!(bytes.get(i), Some(b'.' | b')'))
                    && matches!(bytes.get(i + 1), Some(b' ' | b'\t') | None)
                {
                    i += 1;
                    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                        i += 1;
                    }
                } else {
                    i = digit_start;
                }
            } else if matches!(bytes.get(i), Some(b'-' | b'*' | b'+'))
                && matches!(bytes.get(i + 1), Some(b' ' | b'\t') | None)
            {
                i += 1;
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
            }
        }
        LeafKind::Paragraph
        | LeafKind::BlockQuote { .. }
        | LeafKind::Code { .. }
        | LeafKind::TableCell { .. } => {}
    }

    start + i
}

pub(crate) fn align_run_in_window(
    chunk: &str,
    start: usize,
    limit: usize,
    needle: &str,
    rendered_base: usize,
    source_base: usize,
    require_backtick: bool,
) -> Option<(usize, usize, Vec<SourceMapping>)> {
    let window = &chunk[start..limit];
    for (rel, _) in window.char_indices() {
        let candidate = start + rel;
        if require_backtick && detect_opening_backticks(chunk, start, candidate).is_none() {
            continue;
        }
        if let Some((end, mappings)) =
            match_text_at(chunk, candidate, limit, needle, rendered_base, source_base)
        {
            return Some((candidate, end, mappings));
        }
    }
    None
}

fn match_text_at(
    chunk: &str,
    start: usize,
    limit: usize,
    needle: &str,
    rendered_base: usize,
    source_base: usize,
) -> Option<(usize, Vec<SourceMapping>)> {
    let mut pos = start;
    let mut rendered_offset = rendered_base;
    let mut mappings: Vec<SourceMapping> = Vec::new();

    for ch in needle.chars() {
        let remaining = &chunk[pos..limit];
        if remaining.starts_with(ch) {
            let len = ch.len_utf8();
            push_mapping(&mut mappings, rendered_offset, source_base + pos, len);
            pos += len;
            rendered_offset += len;
            continue;
        }

        if ch.is_ascii_punctuation()
            && remaining.starts_with('\\')
            && remaining[1..].starts_with(ch)
        {
            let len = ch.len_utf8();
            push_mapping(&mut mappings, rendered_offset, source_base + pos + 1, len);
            pos += 1 + len;
            rendered_offset += len;
            continue;
        }

        if ch == ' '
            && let Some(break_len) = match_soft_break(remaining)
        {
            push_mapping(&mut mappings, rendered_offset, source_base + pos, 1);
            pos += break_len;
            rendered_offset += 1;
            continue;
        }

        return None;
    }

    Some((pos, mappings))
}

fn push_mapping(
    mappings: &mut Vec<SourceMapping>,
    rendered_start: usize,
    source_start: usize,
    len: usize,
) {
    if let Some(last) = mappings.last_mut()
        && last.rendered_end() == rendered_start
        && last.source_end() == source_start
    {
        last.len += len;
    } else {
        mappings.push(SourceMapping {
            rendered_start,
            source_start,
            len,
        });
    }
}

pub(crate) fn starts_with_line_break(rest: &str) -> bool {
    match_soft_break(rest).is_some()
}

fn match_soft_break(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'\\') {
        if bytes.get(i + 1) == Some(&b'\n') {
            i += 2;
        } else if bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') {
            i += 3;
        } else {
            return None;
        }
    } else if bytes.get(i) == Some(&b'\n') {
        i += 1;
    } else if bytes.get(i) == Some(&b'\r') && bytes.get(i + 1) == Some(&b'\n') {
        i += 2;
    } else {
        return None;
    }

    while i < bytes.len() {
        if bytes[i] == b' ' || bytes[i] == b'\t' {
            i += 1;
        } else if bytes[i] == b'>' {
            i += 1;
            if bytes.get(i) == Some(&b' ') {
                i += 1;
            }
        } else {
            break;
        }
    }
    Some(i)
}

pub(crate) fn find_paragraph_end(chunk: &str, start: usize) -> usize {
    if let Some(rel) = chunk[start..].find("\n\n") {
        start + rel
    } else if let Some(rel) = chunk[start..].find("\r\n\r\n") {
        start + rel
    } else {
        chunk.len()
    }
}

pub(crate) fn detect_opening_backticks(
    chunk: &str,
    gap_start: usize,
    match_start: usize,
) -> Option<(usize, usize, bool)> {
    let bytes = chunk.as_bytes();
    let mut end = match_start;
    let mut padded_space = false;
    if end > gap_start && bytes[end - 1] == b' ' && end >= gap_start + 2 && bytes[end - 2] == b'`' {
        end -= 1;
        padded_space = true;
    }
    let mut start = end;
    while start > gap_start && bytes[start - 1] == b'`' {
        start -= 1;
    }
    let count = end - start;
    (count > 0).then_some((start, count, padded_space))
}

fn match_closing_backticks(rest: &str, tick_count: usize, padded_space: bool) -> Option<usize> {
    if tick_count == 0 {
        return None;
    }
    let bytes = rest.as_bytes();
    let offset = usize::from(padded_space && bytes.first() == Some(&b' '));
    let ticks = bytes[offset..].iter().take_while(|&&b| b == b'`').count();
    (ticks >= tick_count).then_some(offset + tick_count)
}

fn match_inline_link_closing(rest: &str) -> LinkClose {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b']') {
        return LinkClose::None;
    }
    match bytes.get(1) {
        Some(b'(') => {
            let mut depth = 1usize;
            let mut i = 2usize;
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'\\' => i = (i + 2).min(bytes.len()),
                    b'(' => {
                        depth += 1;
                        i += 1;
                    }
                    b')' => {
                        depth -= 1;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            if depth == 0 {
                LinkClose::Inline(i)
            } else {
                LinkClose::None
            }
        }
        Some(b'[') => rest[2..].find(']').map_or(LinkClose::None, |close_rel| {
            LinkClose::Reference(2 + close_rel + 1)
        }),
        _ => LinkClose::None,
    }
}

pub(crate) fn next_line_end(text: &str, start: usize) -> usize {
    if start >= text.len() {
        return text.len();
    }
    text[start..]
        .find('\n')
        .map_or(text.len(), |rel| start + rel)
}

pub(crate) fn advance_past_newline(text: &str, line_end: usize) -> usize {
    if line_end < text.len() && text.as_bytes()[line_end] == b'\n' {
        line_end + 1
    } else {
        line_end
    }
}

pub(crate) fn strip_blockquote_prefixes(mut line: &str, depth: usize) -> &str {
    for _ in 0..depth {
        let trimmed = line.trim_start_matches(' ');
        if let Some(rest) = trimmed.strip_prefix('>') {
            line = rest.strip_prefix(' ').unwrap_or(rest);
        } else {
            break;
        }
    }
    line
}

pub(crate) fn find_code_line_start(
    raw_line: &str,
    expected: &str,
    blockquote_depth: usize,
    is_fenced: bool,
) -> Option<usize> {
    let raw_no_cr = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let after_bq = strip_blockquote_prefixes(raw_no_cr, blockquote_depth);
    let bq_offset = raw_no_cr.len() - after_bq.len();

    if expected.is_empty() {
        return Some(bq_offset);
    }
    if is_fenced {
        after_bq.find(expected).map(|rel| bq_offset + rel)
    } else {
        let stripped = after_bq
            .strip_prefix("    ")
            .or_else(|| after_bq.strip_prefix('\t'))
            .unwrap_or(after_bq);
        let indent_offset = raw_no_cr.len() - stripped.len();
        stripped.find(expected).map(|rel| indent_offset + rel)
    }
}
