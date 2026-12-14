//! Deterministic, DOM-free text measurement for the slide layout planner.
//!
//! Ported from plexify `packages/docs-engine/src/deck/measure.ts`.

use crate::frames::TextRun;

use super::font_metrics::lookup_em;

const MONO_EM: f32 = 0.6;
const SAFETY: f32 = 1.01;

fn is_mono(font: &str) -> bool {
    matches!(font, "Courier New" | "Liberation Mono" | "Consolas")
}

/// Advance width of one code point in em.
pub(crate) fn char_em(cp: u32, bold: bool, font: &str) -> f32 {
    if is_mono(font) {
        return MONO_EM;
    }
    if let Some(w) = lookup_em(cp, bold) {
        return w;
    }
    if cp >= 0x2e80 { 1.0 } else { 0.65 }
}

/// Width of `text` in points at `size` with optional bold, font, and tracking.
pub(crate) fn text_width(text: &str, size: f32, bold: bool, font: &str, tracking: f32) -> f32 {
    let mut em = 0.0f32;
    let mut n = 0usize;
    for ch in text.chars() {
        em += char_em(ch as u32, bold, font);
        n += 1;
    }
    em * size + (n as f32) * tracking
}

struct Piece {
    word: f32,
    space: f32,
    hard: bool,
    chars: Vec<f32>,
}

fn pieces(runs: &[TextRun]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut cur = Piece {
        word: 0.0,
        space: 0.0,
        hard: false,
        chars: Vec::new(),
    };
    let flush = |out: &mut Vec<Piece>, cur: &mut Piece, space: f32, hard: bool| {
        cur.space = space;
        cur.hard = hard;
        out.push(std::mem::replace(
            cur,
            Piece {
                word: 0.0,
                space: 0.0,
                hard: false,
                chars: Vec::new(),
            },
        ));
    };

    for run in runs {
        let chars: Vec<char> = run.text.chars().collect();
        for (i, &ch) in chars.iter().enumerate() {
            let w = (char_em(ch as u32, run.bold, &run.font) * run.size + run.tracking) * SAFETY;
            if ch == '\n' {
                flush(&mut out, &mut cur, 0.0, true);
                continue;
            }
            if ch == ' ' || ch == '\t' {
                if cur.chars.is_empty() && !out.is_empty() {
                    continue;
                }
                flush(&mut out, &mut cur, w, false);
                continue;
            }
            cur.word += w;
            cur.chars.push(w);
            if matches!(ch, '-' | '\u{2010}')
                && chars.get(i + 1).is_some_and(|next| next.is_alphabetic())
            {
                flush(&mut out, &mut cur, 0.0, false);
            }
        }
    }
    if !cur.chars.is_empty() {
        out.push(cur);
    }
    out
}

/// Greedy line-wrap count and widest line width (points). An empty paragraph still occupies 1 line.
pub(crate) fn wrap(runs: &[TextRun], width: f32) -> (usize, f32) {
    let max = width.max(1.0);
    let mut lines = 1usize;
    let mut line = 0.0f32;
    let mut widest = 0.0f32;
    let mut pending_space = 0.0f32;

    let new_line = |widest: &mut f32, lines: &mut usize, line: &mut f32, pending: &mut f32| {
        *widest = widest.max(*line);
        *lines += 1;
        *line = 0.0;
        *pending = 0.0;
    };

    for p in pieces(runs) {
        if p.word > 0.0 {
            if line > 0.0 && line + pending_space + p.word > max {
                new_line(&mut widest, &mut lines, &mut line, &mut pending_space);
            }
            if p.word > max {
                for c in p.chars {
                    if line > 0.0 && line + c > max {
                        new_line(&mut widest, &mut lines, &mut line, &mut pending_space);
                    }
                    line += c;
                }
            } else {
                line += if line > 0.0 { pending_space } else { 0.0 } + p.word;
            }
        }
        pending_space = p.space;
        if p.hard {
            new_line(&mut widest, &mut lines, &mut line, &mut pending_space);
        }
    }
    widest = widest.max(line);
    (lines, widest)
}
