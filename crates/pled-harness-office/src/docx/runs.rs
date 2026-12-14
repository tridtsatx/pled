//! Runs, running headers/footers, pictures, borders, styles, and list numbering for `.docx`.

use base64::Engine;
use docx_rs::{
    AbstractNumbering, AlignmentType, BorderType, BreakType, FieldCharType,
    Footnote as DocxFootnote, InstrNUMPAGES, InstrPAGE, InstrText, Level, LevelJc, LevelText,
    NumberFormat, Paragraph, Pic, Run as DocxRun, RunFonts, SpecialIndentType, Start, Style,
    StyleType, TableBorder, TableBorderPosition, TableBorders, TableCellBorder,
    TableCellBorderPosition, TableCellBorders, VertAlignType,
};

use crate::ast::{PAGE_TOKEN, PAGES_TOKEN, Run, RunStyle, Running};

use super::Notes;

pub(crate) const MAX_LIST_DEPTH: usize = 6;
pub(crate) const BULLET_GLYPHS: [&str; 3] = ["•", "◦", "▪"];
pub(crate) const LIST_INDENT_STEP: i32 = 720;
pub(crate) const LIST_HANGING: i32 = 360;
const MAX_IMAGE_B64_LEN: usize = 34_000_000;

pub(crate) fn list_indent(depth: usize) -> i32 {
    LIST_INDENT_STEP * (depth as i32 + 1)
}

pub(crate) fn running_paragraph(r: &Running) -> Paragraph {
    let mut p = Paragraph::new();
    if let Some(a) = &r.align {
        p = p.align(match a.as_str() {
            "center" => AlignmentType::Center,
            "right" => AlignmentType::Right,
            _ => AlignmentType::Left,
        });
    }
    for run in &r.runs {
        for piece in split_page_tokens(&run.text) {
            p = p.add_run(match piece {
                Piece::Text(t) => with_text(styled_run(&run.style), t),
                Piece::Page => field_run(&run.style, InstrText::PAGE(InstrPAGE::new())),
                Piece::Pages => field_run(&run.style, InstrText::NUMPAGES(InstrNUMPAGES::new())),
            });
        }
    }
    p
}

#[derive(Debug, PartialEq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    Page,
    Pages,
}

pub(crate) fn split_page_tokens(mut s: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    while let Some(i) = s.find("{{page") {
        let (piece, len) = if s[i..].starts_with(PAGES_TOKEN) {
            (Piece::Pages, PAGES_TOKEN.len())
        } else if s[i..].starts_with(PAGE_TOKEN) {
            (Piece::Page, PAGE_TOKEN.len())
        } else {
            let (head, rest) = s.split_at(i + 2);
            out.push(Piece::Text(head));
            s = rest;
            continue;
        };
        if i > 0 {
            out.push(Piece::Text(&s[..i]));
        }
        out.push(piece);
        s = &s[i + len..];
    }
    if !s.is_empty() {
        out.push(Piece::Text(s));
    }
    out
}

fn field_run(style: &RunStyle, instr: InstrText) -> DocxRun {
    styled_run(style)
        .add_field_char(FieldCharType::Begin, true)
        .add_instr_text(instr)
        .add_field_char(FieldCharType::Separate, false)
        .add_field_char(FieldCharType::End, false)
}

pub(crate) fn decode_data_image(src: &str) -> Option<Pic> {
    let b64 = src.strip_prefix("data:")?.split_once(";base64,")?.1;
    if b64.len() > MAX_IMAGE_B64_LEN {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    std::panic::catch_unwind(|| Pic::new(&bytes)).ok()
}

pub(crate) fn clamp_pic_fit(size: (u32, u32), fit: Option<&str>, max: (u32, u32)) -> (u32, u32) {
    let (w, h) = size;
    let (max_w, max_h) = max;
    if w == 0 || h == 0 {
        return size;
    }
    match fit {
        Some("cover") => {
            if w > max_w {
                let nh = (u64::from(h) * u64::from(max_w) / u64::from(w)) as u32;
                (max_w, nh)
            } else {
                (w, h)
            }
        }
        _ => {
            let wr = f64::from(max_w) / f64::from(w);
            let hr = f64::from(max_h) / f64::from(h);
            let r = wr.min(hr).min(1.0);
            ((f64::from(w) * r) as u32, (f64::from(h) * r) as u32)
        }
    }
}

pub(crate) fn clamp_pic(pic: Pic, fit: Option<&str>, max: (u32, u32)) -> Pic {
    let (w, h) = clamp_pic_fit(pic.size, fit, max);
    pic.size(w, h)
}

pub(crate) fn cell_borders(color: &str) -> TableCellBorders {
    use TableCellBorderPosition::*;
    let mk = |pos| {
        TableCellBorder::new(pos)
            .border_type(BorderType::Single)
            .size(4)
            .color(color)
    };
    TableCellBorders::new()
        .set(mk(Top))
        .set(mk(Bottom))
        .set(mk(Left))
        .set(mk(Right))
}

pub(crate) fn table_borders(color: &str) -> TableBorders {
    use TableBorderPosition::*;
    let mk = |pos| {
        TableBorder::new(pos)
            .border_type(BorderType::Single)
            .size(4)
            .color(color)
    };
    TableBorders::new()
        .set(mk(Top))
        .set(mk(Bottom))
        .set(mk(Left))
        .set(mk(Right))
        .set(mk(InsideH))
        .set(mk(InsideV))
}

pub(crate) fn make_run(r: &Run, notes: &Notes<'_>) -> DocxRun {
    if let Some(word_id) = r.footnote_id.and_then(|id| notes.word_id(id)) {
        let mut run = styled_run(&r.style).add_footnote_reference(DocxFootnote {
            id: word_id,
            content: vec![footnote_body_paragraph(notes.body(word_id))],
        });
        run.run_property = run
            .run_property
            .style("FootnoteReference")
            .vert_align(VertAlignType::SuperScript);
        return run;
    }
    with_text(styled_run(&r.style), &r.text)
}

fn footnote_body_paragraph(runs: &[Run]) -> Paragraph {
    let mut p = Paragraph::new().style("FootnoteText");
    for r in runs {
        p = p.add_run(styled_run(&r.style).add_text(&r.text));
    }
    p
}

fn with_text(mut run: DocxRun, text: &str) -> DocxRun {
    for (i, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
        if i > 0 {
            run = run.add_break(BreakType::TextWrapping);
        }
        for (j, part) in line.split('\t').enumerate() {
            if j > 0 {
                run = run.add_tab();
            }
            if !part.is_empty() {
                run = run.add_text(part);
            }
        }
    }
    run
}

pub(crate) fn styled_run(s: &RunStyle) -> DocxRun {
    let mut run = DocxRun::new();
    if s.bold.unwrap_or(false) {
        run = run.bold();
    }
    if s.italic.unwrap_or(false) {
        run = run.italic();
    }
    if s.underline.unwrap_or(false) {
        run = run.underline("single");
    }
    if let Some(size) = s.size {
        run = run.size((size * 2.0) as usize);
    }
    if let Some(color) = &s.color
        && let Some(hex) = normalize_color(color)
    {
        run = run.color(hex);
    }
    if let Some(font) = &s.font {
        run = run.fonts(RunFonts::new().ascii(font));
    } else if s.mono.unwrap_or(false) {
        run = run.fonts(RunFonts::new().ascii("Courier New"));
    }
    if s.sup.unwrap_or(false) {
        run.run_property = run.run_property.vert_align(VertAlignType::SuperScript);
    }
    run
}

fn named_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "purple" => "800080",
        "gray" | "grey" => "808080",
        "silver" => "c0c0c0",
        "maroon" => "800000",
        "navy" => "000080",
        "teal" => "008080",
        "olive" => "808000",
        "lime" => "00ff00",
        "aqua" | "cyan" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        _ => return None,
    })
}

pub(crate) fn normalize_color(c: &str) -> Option<String> {
    let h = c.trim().trim_start_matches('#').to_ascii_lowercase();
    if let Some(named) = named_color(&h) {
        return Some(named.to_string());
    }
    let h = if h.len() == 3 {
        h.chars().flat_map(|ch| [ch, ch]).collect()
    } else {
        h
    };
    if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(h)
    } else {
        None
    }
}

pub(crate) fn heading_style(level: u8, pt: usize) -> Style {
    let name = format!("Heading{level}");
    Style::new(&name, StyleType::Paragraph)
        .name(format!("Heading {level}"))
        .size(pt * 2)
        .bold()
        .outline_lvl(usize::from(level).saturating_sub(1).min(8))
}

pub(crate) fn footnote_text_style() -> Style {
    Style::new("FootnoteText", StyleType::Paragraph)
        .name("footnote text")
        .size(20)
}

pub(crate) fn footnote_reference_style() -> Style {
    let mut s = Style::new("FootnoteReference", StyleType::Character).name("footnote reference");
    s.run_property = s.run_property.vert_align(VertAlignType::SuperScript);
    s
}

pub(crate) fn bullet_abstract_numbering(id: usize) -> AbstractNumbering {
    let mut a = AbstractNumbering::new(id);
    for depth in 0..MAX_LIST_DEPTH {
        let glyph = BULLET_GLYPHS[depth.min(BULLET_GLYPHS.len() - 1)];
        a = a.add_level(
            Level::new(
                depth,
                Start::new(1),
                NumberFormat::new("bullet"),
                LevelText::new(glyph),
                LevelJc::new("left"),
            )
            .indent(
                Some(list_indent(depth)),
                Some(SpecialIndentType::Hanging(LIST_HANGING)),
                None,
                None,
            ),
        );
    }
    a
}

pub(crate) fn decimal_abstract_numbering(id: usize, base_depth: usize) -> AbstractNumbering {
    let mut a = AbstractNumbering::new(id);
    for rel in 0..(MAX_LIST_DEPTH - base_depth) {
        let text: String = (0..=rel).map(|k| format!("%{}.", k + 1)).collect();
        a = a.add_level(
            Level::new(
                rel,
                Start::new(1),
                NumberFormat::new("decimal"),
                LevelText::new(text),
                LevelJc::new("left"),
            )
            .indent(
                Some(list_indent(base_depth + rel)),
                Some(SpecialIndentType::Hanging(LIST_HANGING)),
                None,
                None,
            ),
        );
    }
    a
}
