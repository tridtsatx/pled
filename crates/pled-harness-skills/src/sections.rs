//! A skill body as sections: the outline the model sees first and the lookup
//! of one section by heading.
//!
//! Sections are Markdown ATX headings (`#`..`######`) outside fenced code. A
//! section runs from its heading line to the next heading of the same or a
//! higher level, so it includes its sub-sections.

/// Headings kept in an outline; more are counted, not listed.
pub const OUTLINE_MAX_ENTRIES: usize = 60;
/// Characters of one heading shown in an outline.
pub const HEADING_MAX_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    pub level: usize,
    /// Byte range of the section in the body, heading line included.
    pub start: usize,
    pub end: usize,
}

impl Section {
    pub fn bytes(&self) -> usize {
        self.end - self.start
    }
}

/// Every heading of `body` in document order.
pub fn sections(body: &str) -> Vec<Section> {
    let mut heads: Vec<(usize, usize, String)> = Vec::new();
    let mut fence: Option<char> = None;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed
            .chars()
            .next()
            .filter(|c| (*c == '`' || *c == '~') && trimmed.starts_with(&c.to_string().repeat(3)));
        match (fence, marker) {
            (None, Some(c)) => fence = Some(c),
            (Some(open), Some(c)) if open == c => fence = None,
            (None, None) => {
                if let Some((level, text)) = heading(line) {
                    heads.push((offset, level, text));
                }
            }
            _ => {}
        }
        offset += line.len();
    }
    let mut out = Vec::with_capacity(heads.len());
    for (i, (start, level, text)) in heads.iter().enumerate() {
        let end = heads[i + 1..]
            .iter()
            .find(|(_, next, _)| next <= level)
            .map_or(body.len(), |(next_start, _, _)| *next_start);
        out.push(Section {
            heading: text.clone(),
            level: *level,
            start: *start,
            end,
        });
    }
    out
}

/// `(level, text)` of an ATX heading line.
fn heading(line: &str) -> Option<(usize, String)> {
    let line = line.trim_end();
    let level = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let text = line[level..]
        .strip_prefix(' ')?
        .trim()
        .trim_end_matches('#');
    let text = text.trim();
    (!text.is_empty()).then(|| (level, text.to_owned()))
}

/// The section a request names: a case-insensitive exact heading, else the
/// first heading containing the request. Matching on the whole heading text
/// (not on the capped outline label) keeps long headings reachable.
pub fn find<'a>(sections: &'a [Section], wanted: &str) -> Option<&'a Section> {
    // Headings are shown neutralized (invisible characters out, wrapper tags defused), so a
    // request made from that display matches on the neutralized form.
    let norm = |text: &str| pled_harness_scan::neutralize(text).to_lowercase();
    let wanted = norm(wanted.trim().trim_start_matches('#').trim());
    if wanted.is_empty() {
        return None;
    }
    sections
        .iter()
        .find(|s| norm(&s.heading) == wanted)
        .or_else(|| sections.iter().find(|s| norm(&s.heading).contains(&wanted)))
}

/// The outline lines: heading, level as indent, size in bytes.
pub fn render_outline(sections: &[Section]) -> String {
    let mut out = String::new();
    for s in sections.iter().take(OUTLINE_MAX_ENTRIES) {
        let indent = "  ".repeat(s.level.saturating_sub(1).min(3));
        let label: String = pled_harness_scan::neutralize(&s.heading)
            .chars()
            .take(HEADING_MAX_CHARS)
            .collect();
        out.push_str(&format!("{indent}- {label} ({} B)\n", s.bytes()));
    }
    if sections.len() > OUTLINE_MAX_ENTRIES {
        out.push_str(&format!(
            "... {} more headings\n",
            sections.len() - OUTLINE_MAX_ENTRIES
        ));
    }
    out
}

/// `text` cut to at most `max` bytes on a char boundary.
pub fn clip_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}
