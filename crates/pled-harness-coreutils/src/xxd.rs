//! `xxd [-l LEN] [-s SEEK] [-c COLS] [-p] [FILE]` and `xxd -r [-p] [FILE]` (hex back to bytes:
//! `-s`, `-l` and `-c` are not supported together with `-r`).

use std::path::Path;

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::io::inputs;
use crate::{MAX_OUTPUT_BYTES, UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "xxd_tests.rs"]
mod xxd_tests;

pub fn xxd(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        val("l", 'l', "len"),
        val("s", 's', "seek"),
        val("c", 'c', "cols"),
        sw("p", 'p', "plain"),
        sw("r", 'r', "revert"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() > 1 {
        return Err(UtilError::usage("expected at most one input"));
    }
    if p.has("r") {
        if p.has("l") || p.has("s") || p.has("c") {
            return Err(UtilError::usage("-l, -s and -c are not supported with -r"));
        }
        let data = match inputs(&p.operands, stdin, cwd)?.into_iter().next() {
            Some(input) => input.data,
            None => Vec::new(),
        };
        return revert(&String::from_utf8_lossy(&data), p.has("p")).map(UtilOutput::ok);
    }
    let cols = match p.get("c") {
        Some(c) => parse_usize("column count", c)?,
        None => 16,
    };
    if cols == 0 || cols > 256 {
        return Err(UtilError::usage("column count must be between 1 and 256"));
    }
    let seek = match p.get("s") {
        Some(s) => parse_usize("seek offset", s)?,
        None => 0,
    };
    let data = match inputs(&p.operands, stdin, cwd)?.into_iter().next() {
        Some(input) => input.data,
        None => Vec::new(),
    };
    let start = seek.min(data.len());
    let end = match p.get("l") {
        Some(l) => start
            .saturating_add(parse_usize("length", l)?)
            .min(data.len()),
        None => data.len(),
    };
    let slice = &data[start..end];
    let mut out = String::new();
    if p.has("p") {
        for chunk in slice.chunks(30) {
            for byte in chunk {
                out.push_str(&format!("{byte:02x}"));
            }
            out.push('\n');
        }
        return Ok(UtilOutput::ok(out));
    }
    let hex_width = cols * 2 + cols.div_ceil(2) - 1;
    for (row, chunk) in slice.chunks(cols).enumerate() {
        let mut hex = String::new();
        for (i, byte) in chunk.iter().enumerate() {
            hex.push_str(&format!("{byte:02x}"));
            if i % 2 == 1 && i + 1 < chunk.len() {
                hex.push(' ');
            }
        }
        let ascii: String = chunk
            .iter()
            .map(|b| {
                if (0x20..0x7f).contains(b) {
                    *b as char
                } else {
                    '.'
                }
            })
            .collect();
        out.push_str(&format!(
            "{:08x}: {hex:<hex_width$}  {ascii}\n",
            start + row * cols
        ));
    }
    Ok(UtilOutput::ok(out))
}

/// Hex text back to bytes. Plain (`-p`): hex digit pairs, whitespace ignored. Otherwise the
/// `xxd` dump format: `OFFSET: HEX HEX ...  TEXT` per line, the offset placing the bytes
/// (a gap is filled with zeros); the text column after two spaces is ignored.
fn revert(text: &str, plain: bool) -> Result<Vec<u8>, UtilError> {
    let mut out: Vec<u8> = Vec::new();
    if plain {
        let mut high: Option<u8> = None;
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            let digit = c
                .to_digit(16)
                .ok_or_else(|| UtilError::failed(format!("invalid hex digit '{c}'")))?
                as u8;
            match high.take() {
                Some(h) => push_capped(&mut out, h << 4 | digit)?,
                None => high = Some(digit),
            }
        }
        if high.is_some() {
            return Err(UtilError::failed("odd number of hex digits"));
        }
        return Ok(out);
    }
    for line in text.lines().map(|l| l.trim_end_matches('\r')) {
        if line.trim().is_empty() {
            continue;
        }
        let (offset, rest) = line
            .split_once(':')
            .ok_or_else(|| UtilError::failed(format!("invalid input line '{line}'")))?;
        let offset = usize::from_str_radix(offset.trim(), 16)
            .map_err(|_| UtilError::failed(format!("invalid offset '{}'", offset.trim())))?;
        if offset > MAX_OUTPUT_BYTES {
            return Err(UtilError::failed("offset beyond the output limit"));
        }
        if offset > out.len() {
            out.resize(offset, 0);
        }
        let mut at = offset;
        let mut chars = rest.chars().peekable();
        let mut after_space = false;
        while let Some(&c) = chars.peek() {
            if let Some(high) = c.to_digit(16) {
                chars.next();
                let Some(low) = chars.next().and_then(|d| d.to_digit(16)) else {
                    break;
                };
                let byte = (high << 4 | low) as u8;
                if at < out.len() {
                    out[at] = byte;
                } else {
                    push_capped(&mut out, byte)?;
                }
                at += 1;
                after_space = false;
            } else if c == ' ' && !after_space {
                chars.next();
                after_space = true;
            } else {
                break;
            }
        }
    }
    Ok(out)
}

fn push_capped(out: &mut Vec<u8>, byte: u8) -> Result<(), UtilError> {
    if out.len() >= MAX_OUTPUT_BYTES {
        return Err(UtilError::failed("output too large"));
    }
    out.push(byte);
    Ok(())
}
