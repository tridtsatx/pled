//! `cat [-n] [-b] [-s] [-E] [-T] [-A] [-v] [FILE...]`.

use std::path::Path;

use crate::args::{Flag, parse, sw};
use crate::io::inputs;
use crate::{UtilOutput, UtilResult};

#[cfg(test)]
#[path = "cat_tests.rs"]
mod cat_tests;

struct Show {
    ends: bool,
    tabs: bool,
    nonprinting: bool,
}

fn push_byte(out: &mut Vec<u8>, byte: u8, show: &Show) {
    match byte {
        b'\t' if show.tabs => out.extend_from_slice(b"^I"),
        b'\n' => {}
        b if show.nonprinting && b < 0x20 => {
            out.push(b'^');
            out.push(b + 0x40);
        }
        b if show.nonprinting && b == 0x7f => out.extend_from_slice(b"^?"),
        other => out.push(other),
    }
}

/// `cat`: concatenate inputs, optionally numbering and marking lines.
pub fn cat(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("n", 'n', "number"),
        sw("b", 'b', "number-nonblank"),
        sw("s", 's', "squeeze-blank"),
        sw("E", 'E', "show-ends"),
        sw("T", 'T', "show-tabs"),
        sw("A", 'A', "show-all"),
        sw("v", 'v', "show-nonprinting"),
    ];
    let p = parse(args, SPEC, false)?;
    let all = p.has("A");
    let show = Show {
        ends: p.has("E") || all,
        tabs: p.has("T") || all,
        nonprinting: p.has("v") || all,
    };
    let number = p.has("n") || p.has("b");
    let number_nonblank = p.has("b");
    let squeeze = p.has("s");

    let mut data: Vec<u8> = Vec::new();
    for input in inputs(&p.operands, stdin, cwd)? {
        data.extend_from_slice(&input.data);
    }

    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut line_no: u64 = 0;
    let mut previous_blank = false;
    let mut rest: &[u8] = &data;
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|b| *b == b'\n')
            .map_or(rest.len(), |i| i + 1);
        let (line, tail) = rest.split_at(end);
        rest = tail;
        let blank = line == b"\n";
        if squeeze && blank && previous_blank {
            continue;
        }
        previous_blank = blank;
        if number && (!number_nonblank || !blank) {
            line_no += 1;
            out.extend_from_slice(format!("{line_no:>6}\t").as_bytes());
        }
        for &byte in line {
            if byte == b'\n' {
                if show.ends {
                    out.push(b'$');
                }
                out.push(b'\n');
            } else {
                push_byte(&mut out, byte, &show);
            }
        }
    }
    Ok(UtilOutput::ok(out))
}
