//! `od [-A n|o|d|x] [-j SKIP] [-N COUNT] [-t TYPE]... [-v] [-w BYTES] [FILE...]` plus the
//! legacy letters `-a -b -c -d -h -i -l -o -s -x`.
//!
//! TYPE is `a` (named characters), `c` (C escapes), or `d`, `u`, `o`, `x` followed by a size
//! (`1 2 4 8` or `C S I L`; default 4), little-endian. Not supported (an explicit error):
//! floating point types (`-f`, `-t f`), the `z` suffix and multi-byte characters for `c`
//! (bytes are shown as octal). Repeated identical lines print as `*` unless `-v`.
//! Formats from several `-t` come first, in order; legacy letters follow in a fixed order.

use std::path::Path;

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::io::inputs;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "od_tests.rs"]
mod od_tests;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Named,
    Char,
    Signed,
    Unsigned,
    Octal,
    Hex,
}

#[derive(Clone, Copy)]
struct Format {
    kind: Kind,
    size: usize,
}

impl Format {
    /// Printed width of one field, without its separating space.
    fn width(self) -> usize {
        match (self.kind, self.size) {
            (Kind::Named | Kind::Char, _) => 3,
            (Kind::Octal, 1) => 3,
            (Kind::Octal, 2) => 6,
            (Kind::Octal, 4) => 11,
            (Kind::Octal, _) => 22,
            (Kind::Hex, s) => 2 * s,
            (Kind::Unsigned, 1) => 3,
            (Kind::Unsigned, 2) => 5,
            (Kind::Unsigned, 4) => 10,
            (Kind::Unsigned, _) => 20,
            (Kind::Signed, 1) => 4,
            (Kind::Signed, 2) => 6,
            (Kind::Signed, 4) => 11,
            (Kind::Signed, _) => 20,
        }
    }
}

const NAMES: [&str; 33] = [
    "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel", "bs", "ht", "nl", "vt", "ff", "cr",
    "so", "si", "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb", "can", "em", "sub", "esc",
    "fs", "gs", "rs", "us", "sp",
];

fn parse_types(spec: &str, out: &mut Vec<Format>) -> Result<(), UtilError> {
    let mut chars = spec.chars().peekable();
    while let Some(c) = chars.next() {
        let kind = match c {
            'a' => Kind::Named,
            'c' => Kind::Char,
            'd' => Kind::Signed,
            'u' => Kind::Unsigned,
            'o' => Kind::Octal,
            'x' => Kind::Hex,
            'f' | 'z' => {
                return Err(UtilError::usage(format!("type '{c}' is not supported")));
            }
            other => return Err(UtilError::usage(format!("invalid type string '{other}'"))),
        };
        let size = if matches!(kind, Kind::Named | Kind::Char) {
            1
        } else {
            let mut digits = String::new();
            while let Some(d) = chars.next_if(|d| d.is_ascii_digit()) {
                digits.push(d);
            }
            match (digits.as_str(), chars.peek()) {
                ("", Some('C')) => {
                    chars.next();
                    1
                }
                ("", Some('S')) => {
                    chars.next();
                    2
                }
                ("", Some('I')) => {
                    chars.next();
                    4
                }
                ("", Some('L')) => {
                    chars.next();
                    8
                }
                ("", _) => 4,
                (d, _) => d.parse().unwrap_or(0),
            }
        };
        if ![1, 2, 4, 8].contains(&size) {
            return Err(UtilError::usage(format!("invalid type size in '{spec}'")));
        }
        out.push(Format { kind, size });
    }
    Ok(())
}

fn field(format: Format, bytes: &[u8]) -> String {
    let mut raw = [0u8; 8];
    raw[..bytes.len()].copy_from_slice(bytes);
    let value = u64::from_le_bytes(raw);
    let width = format.width();
    match format.kind {
        Kind::Named => {
            let b = bytes[0] & 0x7f;
            match NAMES.get(usize::from(b)) {
                Some(name) => (*name).to_string(),
                None if b == 0x7f => "del".to_string(),
                None => char::from(b).to_string(),
            }
        }
        Kind::Char => match bytes[0] {
            0 => "\\0".to_string(),
            7 => "\\a".to_string(),
            8 => "\\b".to_string(),
            9 => "\\t".to_string(),
            10 => "\\n".to_string(),
            11 => "\\v".to_string(),
            12 => "\\f".to_string(),
            13 => "\\r".to_string(),
            b @ 0x20..=0x7e => char::from(b).to_string(),
            b => format!("{b:03o}"),
        },
        Kind::Octal => format!("{value:0width$o}"),
        Kind::Hex => format!("{value:0width$x}"),
        Kind::Unsigned => value.to_string(),
        Kind::Signed => {
            let shift = 64 - 8 * format.size as u32;
            (((value << shift) as i64) >> shift).to_string()
        }
    }
}

pub fn od(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        val("A", 'A', "address-radix"),
        val("j", 'j', "skip-bytes"),
        val("N", 'N', "read-bytes"),
        val("t", 't', "format"),
        sw("v", 'v', "output-duplicates"),
        val("w", 'w', "width"),
        sw("a", 'a', ""),
        sw("b", 'b', ""),
        sw("c", 'c', ""),
        sw("d", 'd', ""),
        sw("h", 'h', ""),
        sw("i", 'i', ""),
        sw("l", 'l', ""),
        sw("o", 'o', ""),
        sw("s", 's', ""),
        sw("x", 'x', ""),
    ];
    let p = parse(args, SPEC, false)?;
    let mut formats = Vec::new();
    for spec in p.all("t") {
        parse_types(spec, &mut formats)?;
    }
    for (id, spec) in [
        ("a", "a"),
        ("b", "o1"),
        ("c", "c"),
        ("d", "u2"),
        ("h", "x2"),
        ("i", "d4"),
        ("l", "d8"),
        ("o", "o2"),
        ("s", "d2"),
        ("x", "x2"),
    ] {
        if p.has(id) {
            parse_types(spec, &mut formats)?;
        }
    }
    if formats.is_empty() {
        parse_types("o2", &mut formats)?;
    }
    let radix = match p.get("A").unwrap_or("o") {
        "o" => Some(8u32),
        "d" => Some(10),
        "x" => Some(16),
        "n" => None,
        other => {
            return Err(UtilError::usage(format!(
                "invalid address radix '{other}' (use o, d, x or n)"
            )));
        }
    };
    let per_line = match p.get("w") {
        Some(w) => parse_usize("line width", w)?,
        None => 16,
    };
    if per_line == 0 || per_line > 4096 || formats.iter().any(|f| per_line % f.size != 0) {
        return Err(UtilError::usage(
            "line width must be a positive multiple of every type size",
        ));
    }
    let skip = match p.get("j") {
        Some(j) => parse_usize("skip count", j)?,
        None => 0,
    };

    let mut data = Vec::new();
    for input in inputs(&p.operands, stdin, cwd)? {
        data.extend_from_slice(&input.data);
    }
    let start = skip.min(data.len());
    let end = match p.get("N") {
        Some(n) => start
            .saturating_add(parse_usize("count", n)?)
            .min(data.len()),
        None => data.len(),
    };
    let data = &data[start..end];

    let address = |offset: usize| -> String {
        match radix {
            Some(8) => format!("{offset:07o}"),
            Some(10) => format!("{offset:07}"),
            Some(_) => format!("{offset:06x}"),
            None => String::new(),
        }
    };
    let pad = " ".repeat(address(0).len());
    let mut out = String::new();
    let mut previous: Option<&[u8]> = None;
    let mut squeezing = false;
    for (n, chunk) in data.chunks(per_line).enumerate() {
        if !p.has("v") && chunk.len() == per_line && previous == Some(chunk) {
            if !squeezing {
                out.push_str("*\n");
                squeezing = true;
            }
            continue;
        }
        squeezing = false;
        previous = Some(chunk);
        for (i, format) in formats.iter().enumerate() {
            if i == 0 {
                out.push_str(&address(start + n * per_line));
            } else {
                out.push_str(&pad);
            }
            for element in chunk.chunks(format.size) {
                let text = field(*format, element);
                out.push(' ');
                out.push_str(&format!("{text:>w$}", w = format.width()));
            }
            out.push('\n');
        }
    }
    if radix.is_some() {
        out.push_str(&address(start + data.len()));
        out.push('\n');
    }
    Ok(UtilOutput::ok(out))
}
