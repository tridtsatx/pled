//! Embedded IBM Plex Sans fonts (Latin + Cyrillic) with Type0/Identity-H + ToUnicode CMap.

use std::collections::BTreeMap;
use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Filter, Finish, Name, Pdf, Rect, Ref, Str};
use ttf_parser::Face;

use crate::error::OfficeError;

const REGULAR_TTF: &[u8] = include_bytes!("../../assets/IBMPlexSans-Regular.ttf");
const SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/IBMPlexSans-SemiBold.ttf");

#[derive(Debug, Clone)]
pub(crate) struct StyledSpan {
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) bold: bool,
    pub(crate) color: (f32, f32, f32),
}

pub(crate) struct EmbeddedFont {
    face: Face<'static>,
    raw_bytes: &'static [u8],
    ps_name: &'static [u8],
    weight: u16,
    stem_v: f32,
    units_per_em: f32,
    used: BTreeMap<u16, (char, f32)>,
}

impl EmbeddedFont {
    fn new(
        raw_bytes: &'static [u8],
        ps_name: &'static [u8],
        weight: u16,
        stem_v: f32,
    ) -> Result<Self, OfficeError> {
        let face = Face::parse(raw_bytes, 0)
            .map_err(|e| OfficeError::Render(format!("failed to parse bundled TTF font: {e}")))?;
        let units_per_em = f32::from(face.units_per_em().max(1));
        Ok(Self {
            face,
            raw_bytes,
            ps_name,
            weight,
            stem_v,
            units_per_em,
            used: BTreeMap::new(),
        })
    }

    fn resolve_glyph(&self, ch: char) -> Option<(u16, char)> {
        let normalized = match ch {
            '\t' | '\u{00A0}' | '\u{2007}' | '\u{202F}' => ' ',
            '\r' | '\n' => return None,
            other => other,
        };
        if let Some(gid) = self.face.glyph_index(normalized) {
            return Some((gid.0, normalized));
        }
        if let Some(gid) = self.face.glyph_index('?') {
            return Some((gid.0, '?'));
        }
        self.face.glyph_index('.').map(|g| (g.0, '.'))
    }

    fn width_1000(&self, gid: u16) -> f32 {
        let adv = self
            .face
            .glyph_hor_advance(ttf_parser::GlyphId(gid))
            .unwrap_or(500);
        f32::from(adv) * 1000.0 / self.units_per_em
    }

    pub(crate) fn encode(&mut self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() * 2);
        for ch in text.chars() {
            if let Some((gid, mapped)) = self.resolve_glyph(ch) {
                let width = self.width_1000(gid);
                self.used.entry(gid).or_insert((mapped, width));
                out.extend_from_slice(&gid.to_be_bytes());
            }
        }
        out
    }

    pub(crate) fn measure(&self, text: &str, size: f32) -> f32 {
        let scale = size / 1000.0;
        let mut total = 0.0f32;
        for ch in text.chars() {
            if let Some((gid, _)) = self.resolve_glyph(ch) {
                total += self.width_1000(gid) * scale;
            }
        }
        total
    }

    pub(crate) fn write_to_pdf(
        &self,
        pdf: &mut Pdf,
        next_id: &mut i32,
    ) -> Result<Ref, OfficeError> {
        let mut alloc = || {
            let r = Ref::new(*next_id);
            *next_id += 1;
            r
        };
        let type0_ref = alloc();
        let cid_ref = alloc();
        let desc_ref = alloc();
        let file_ref = alloc();
        let cmap_ref = alloc();

        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(self.raw_bytes)?;
        let compressed = enc.finish()?;
        let mut font_stream = pdf.stream(file_ref, &compressed);
        font_stream.filter(Filter::FlateDecode);
        font_stream.pair(Name(b"Length1"), self.raw_bytes.len() as i32);
        font_stream.finish();

        let mut cmap = UnicodeCmap::new(
            Name(b"Adobe-Identity-UCS"),
            SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"UCS"),
                supplement: 0,
            },
        );
        if self.used.is_empty() {
            if let Some((gid, mapped)) = self.resolve_glyph(' ') {
                cmap.pair(gid, mapped);
            }
        } else {
            for (&gid, &(ch, _)) in &self.used {
                cmap.pair(gid, ch);
            }
        }
        let cmap_bytes = cmap.finish();
        pdf.cmap(cmap_ref, cmap_bytes.as_slice());

        let scale = 1000.0 / self.units_per_em;
        let bb = self.face.global_bounding_box();
        let ascent = f32::from(self.face.ascender()) * scale;
        let descent = f32::from(self.face.descender()) * scale;
        let cap_height = self
            .face
            .capital_height()
            .map_or(ascent * 0.72, |v| f32::from(v) * scale);

        let mut desc = pdf.font_descriptor(desc_ref);
        desc.name(Name(self.ps_name));
        desc.family(Str(b"IBM Plex Sans"));
        desc.weight(self.weight);
        desc.flags(FontFlags::NON_SYMBOLIC);
        desc.bbox(Rect::new(
            f32::from(bb.x_min) * scale,
            f32::from(bb.y_min) * scale,
            f32::from(bb.x_max) * scale,
            f32::from(bb.y_max) * scale,
        ));
        desc.italic_angle(self.face.italic_angle());
        desc.ascent(ascent);
        desc.descent(descent);
        desc.cap_height(cap_height);
        desc.stem_v(self.stem_v);
        desc.font_file2(file_ref);
        desc.finish();

        let mut cid = pdf.cid_font(cid_ref);
        cid.subtype(CidFontType::Type2);
        cid.base_font(Name(self.ps_name));
        cid.system_info(SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        });
        cid.font_descriptor(desc_ref);
        cid.cid_to_gid_map_predefined(Name(b"Identity"));
        cid.default_width(500.0);
        let mut widths = cid.widths();
        for (&gid, &(_, w)) in &self.used {
            widths.consecutive(gid, [w]);
        }
        widths.finish();
        cid.finish();

        let mut type0 = pdf.type0_font(type0_ref);
        type0.base_font(Name(self.ps_name));
        type0.encoding_predefined(Name(b"Identity-H"));
        type0.descendant_font(cid_ref);
        type0.to_unicode(cmap_ref);
        type0.finish();

        Ok(type0_ref)
    }
}

pub(crate) struct FontSet {
    pub(crate) regular: EmbeddedFont,
    pub(crate) bold: EmbeddedFont,
}

impl FontSet {
    pub(crate) fn load() -> Result<Self, OfficeError> {
        Ok(Self {
            regular: EmbeddedFont::new(REGULAR_TTF, b"IBMPlexSans-Regular", 400, 80.0)?,
            bold: EmbeddedFont::new(SEMIBOLD_TTF, b"IBMPlexSans-SemiBold", 600, 120.0)?,
        })
    }

    pub(crate) fn encode(&mut self, text: &str, bold: bool) -> Vec<u8> {
        if bold {
            self.bold.encode(text)
        } else {
            self.regular.encode(text)
        }
    }

    pub(crate) fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        if bold {
            self.bold.measure(text, size)
        } else {
            self.regular.measure(text, size)
        }
    }

    /// Word-wrap plain text within `max_width`, breaking overly long tokens by character.
    pub(crate) fn wrap_text(
        &self,
        text: &str,
        max_width: f32,
        size: f32,
        bold: bool,
    ) -> Vec<String> {
        let cap = max_width.max(size.max(8.0));
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut cur = String::new();
            let mut cur_w = 0.0f32;
            for word in para.split_whitespace() {
                let word_w = self.measure(word, size, bold);
                if cur.is_empty() {
                    if word_w <= cap {
                        cur.push_str(word);
                        cur_w = word_w;
                    } else {
                        push_broken_word(
                            self, word, cap, size, bold, &mut cur, &mut cur_w, &mut lines,
                        );
                    }
                    continue;
                }
                let space_w = self.measure(" ", size, bold);
                if cur_w + space_w + word_w <= cap {
                    cur.push(' ');
                    cur.push_str(word);
                    cur_w += space_w + word_w;
                } else {
                    lines.push(std::mem::take(&mut cur));
                    cur_w = 0.0;
                    if word_w <= cap {
                        cur.push_str(word);
                        cur_w = word_w;
                    } else {
                        push_broken_word(
                            self, word, cap, size, bold, &mut cur, &mut cur_w, &mut lines,
                        );
                    }
                }
            }
            lines.push(cur);
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// Wrap mixed-style spans into lines within `max_width`, preserving bold/color/size.
    pub(crate) fn wrap_spans(&self, spans: &[StyledSpan], max_width: f32) -> Vec<Vec<StyledSpan>> {
        let cap = max_width.max(12.0);
        let mut lines: Vec<Vec<StyledSpan>> = Vec::new();
        let mut cur: Vec<StyledSpan> = Vec::new();
        let mut cur_w = 0.0f32;

        let flush = |lines: &mut Vec<Vec<StyledSpan>>, cur: &mut Vec<StyledSpan>, w: &mut f32| {
            lines.push(std::mem::take(cur));
            *w = 0.0;
        };

        for span in spans {
            let mut segments = span.text.split('\n').peekable();
            while let Some(seg) = segments.next() {
                for token in split_keep_spaces(seg) {
                    let is_space = token.chars().all(char::is_whitespace);
                    let w = self.measure(token, span.size, span.bold);
                    if is_space && cur.is_empty() {
                        continue;
                    }
                    if !cur.is_empty() && !is_space && cur_w + w > cap {
                        trim_trailing_space(&mut cur);
                        flush(&mut lines, &mut cur, &mut cur_w);
                    }
                    if !is_space && w > cap {
                        for ch in token.chars() {
                            let mut buf = [0u8; 4];
                            let s = ch.encode_utf8(&mut buf);
                            let cw = self.measure(s, span.size, span.bold);
                            if !cur.is_empty() && cur_w + cw > cap {
                                flush(&mut lines, &mut cur, &mut cur_w);
                            }
                            append_span(&mut cur, s, span);
                            cur_w += cw;
                        }
                    } else {
                        append_span(&mut cur, token, span);
                        cur_w += w;
                    }
                }
                if segments.peek().is_some() {
                    trim_trailing_space(&mut cur);
                    flush(&mut lines, &mut cur, &mut cur_w);
                }
            }
        }
        trim_trailing_space(&mut cur);
        if !cur.is_empty() || lines.is_empty() {
            lines.push(cur);
        }
        lines
    }
}

#[allow(clippy::too_many_arguments)]
fn push_broken_word(
    fonts: &FontSet,
    word: &str,
    cap: f32,
    size: f32,
    bold: bool,
    cur: &mut String,
    cur_w: &mut f32,
    lines: &mut Vec<String>,
) {
    for ch in word.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let cw = fonts.measure(s, size, bold);
        if !cur.is_empty() && *cur_w + cw > cap {
            lines.push(std::mem::take(cur));
            *cur_w = 0.0;
        }
        cur.push(ch);
        *cur_w += cw;
    }
}

fn split_keep_spaces(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_space: Option<bool> = None;
    for (idx, ch) in s.char_indices() {
        let ws = ch.is_whitespace();
        match in_space {
            None => {
                start = idx;
                in_space = Some(ws);
            }
            Some(prev) if prev != ws => {
                out.push(&s[start..idx]);
                start = idx;
                in_space = Some(ws);
            }
            Some(_) => {}
        }
    }
    if in_space.is_some() {
        out.push(&s[start..]);
    }
    out
}

fn append_span(line: &mut Vec<StyledSpan>, text: &str, style: &StyledSpan) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = line.last_mut()
        && last.bold == style.bold
        && (last.size - style.size).abs() < 0.01
        && last.color == style.color
    {
        last.text.push_str(text);
    } else {
        line.push(StyledSpan {
            text: text.to_string(),
            size: style.size,
            bold: style.bold,
            color: style.color,
        });
    }
}

fn trim_trailing_space(line: &mut Vec<StyledSpan>) {
    while let Some(last) = line.last_mut() {
        let trimmed = last.text.trim_end();
        if trimmed.is_empty() {
            line.pop();
        } else {
            last.text.truncate(trimmed.len());
            break;
        }
    }
}
