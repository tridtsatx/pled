//! A deliberately small `sed`: `s/re/repl/[gpI][N]`, `y///`, `p`, `d`, with line, `$`,
//! `/re/` and `N,M` addresses (and `!`). Commands separate with `;`, newlines or repeated
//! `-e`. Regexes are POSIX basic (`-E`/`-r`: extended) and may use back-references
//! ([`crate::re`]). `-i[SUFFIX]` edits files in place (UTF-8 files only), keeping a backup
//! named by SUFFIX (`*` stands for the file name); without it files are never changed.

use std::path::Path;

use crate::args::{Flag, parse, sw, val};
use crate::io::{io_error, joined_text, read_file, resolve, text_lines};
use crate::sed_script::{Cmd, Op, parse_script, substitute, translate};
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "sed_tests.rs"]
mod sed_tests;

/// Pull `-i[SUFFIX]` / `--in-place[=SUFFIX]` out of `args`: the suffix is attached to the
/// option (`-i.bak`, `-Ei.bak`), never a separate word, so the generic parser cannot do it.
fn extract_in_place(args: &[String]) -> (Vec<String>, Option<String>) {
    let mut rest = Vec::new();
    let mut suffix = None;
    let mut options_done = false;
    let mut skip_value = false;
    for arg in args {
        if options_done || skip_value || !arg.starts_with('-') || arg == "-" {
            skip_value = false;
            rest.push(arg.clone());
        } else if arg == "--" {
            options_done = true;
            rest.push(arg.clone());
        } else if arg == "--in-place" {
            suffix = Some(String::new());
        } else if let Some(s) = arg.strip_prefix("--in-place=") {
            suffix = Some(s.to_string());
        } else if arg.starts_with("--") {
            rest.push(arg.clone());
        } else {
            let mut kept = String::from("-");
            let mut chars = arg[1..].chars();
            while let Some(c) = chars.next() {
                match c {
                    'i' => {
                        suffix = Some(chars.by_ref().collect());
                        break;
                    }
                    'e' => {
                        kept.push(c);
                        let tail: String = chars.by_ref().collect();
                        kept.push_str(&tail);
                        skip_value = tail.is_empty();
                        break;
                    }
                    other => kept.push(other),
                }
            }
            if kept != "-" {
                rest.push(kept);
            }
        }
    }
    (rest, suffix)
}

/// Whether `args` ask `sed` to edit files in place (`-i`, `-i.bak`, `--in-place`).
pub fn edits_in_place(args: &[String]) -> bool {
    extract_in_place(args).1.is_some()
}

/// Run `cmds` over one text and return the output.
fn process(cmds: &mut [Cmd], text: &str, quiet: bool) -> Result<String, UtilError> {
    for cmd in cmds.iter_mut() {
        cmd.reset();
    }
    let lines = text_lines(text);
    let total = lines.len();
    let mut out = String::new();
    let mut last_autoprinted = false;
    for (idx, original) in lines.iter().enumerate() {
        let n = idx + 1;
        let is_last = n == total;
        let mut line = (*original).to_string();
        let mut deleted = false;
        for cmd in cmds.iter_mut() {
            if !cmd.selects(n, is_last, &line)? {
                continue;
            }
            match &cmd.op {
                Op::Print => {
                    out.push_str(&line);
                    out.push('\n');
                }
                Op::Delete => {
                    deleted = true;
                    break;
                }
                Op::Subst {
                    re,
                    repl,
                    global,
                    nth,
                    print,
                } => {
                    if let Some(new_line) = substitute(re, repl, *global, *nth, &line)? {
                        line = new_line;
                        if *print {
                            out.push_str(&line);
                            out.push('\n');
                        }
                    }
                }
                Op::Translate(map) => line = translate(map, &line),
            }
        }
        if !deleted && !quiet {
            out.push_str(&line);
            out.push('\n');
            last_autoprinted = is_last;
        }
    }
    if last_autoprinted && !text.ends_with('\n') {
        out.pop();
    }
    Ok(out)
}

/// Backup path for `path`: SUFFIX appended, or with `*` the name SUFFIX makes of the file's.
fn backup_path(path: &Path, suffix: &str) -> std::path::PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let backup = if suffix.contains('*') {
        suffix.replace('*', &name)
    } else {
        format!("{name}{suffix}")
    };
    path.with_file_name(backup)
}

/// Edit each file in place; failures are reported per file and the rest still run.
fn edit_in_place(
    cmds: &mut [Cmd],
    files: &[String],
    suffix: &str,
    quiet: bool,
    cwd: &Path,
) -> UtilResult {
    if files.is_empty() {
        return Err(UtilError::usage("no input files"));
    }
    let mut errors = Vec::new();
    for name in files {
        let path = resolve(cwd, name);
        let result = (|| -> Result<(), UtilError> {
            let data = read_file(cwd, name)?;
            let text = String::from_utf8(data).map_err(|_| {
                UtilError::failed(format!(
                    "{name}: not valid UTF-8, refusing to edit in place"
                ))
            })?;
            let out = process(cmds, &text, quiet)?;
            if !suffix.is_empty() {
                let backup = backup_path(&path, suffix);
                std::fs::copy(&path, &backup).map_err(|e| io_error(name, &e))?;
            }
            std::fs::write(&path, out).map_err(|e| io_error(name, &e))
        })();
        if let Err(e) = result {
            errors.push(format!("sed: can't edit {e}\n"));
        }
    }
    let mut result = UtilOutput::with_code(Vec::new(), if errors.is_empty() { 0 } else { 4 });
    result.stderr = errors.concat();
    Ok(result)
}

pub(crate) fn options(args: &[String]) -> Result<(crate::args::Parsed, Option<String>), UtilError> {
    const SPEC: &[Flag] = &[
        sw("n", 'n', "quiet"),
        sw("n", '\0', "silent"),
        sw("E", 'E', "regexp-extended"),
        sw("E", 'r', ""),
        sw("s", 's', "separate"),
        val("e", 'e', "expression"),
    ];
    let (rest, in_place) = extract_in_place(args);
    Ok((parse(&rest, SPEC, false)?, in_place))
}

/// `sed [-n] [-E|-r] [-s] [-i[SUFFIX]] (-e SCRIPT)... | SCRIPT [FILE...]`
pub fn sed(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    let (p, in_place) = options(args)?;
    let scripts = p.all("e");
    let (script, files): (String, Vec<String>) = if scripts.is_empty() {
        match p.operands.split_first() {
            Some((first, rest)) => (first.clone(), rest.to_vec()),
            None => return Err(UtilError::usage("missing script")),
        }
    } else {
        (scripts.join("\n"), p.operands.clone())
    };
    let mut cmds = parse_script(&script, p.has("E"))?;
    let quiet = p.has("n");
    if let Some(suffix) = in_place {
        return edit_in_place(&mut cmds, &files, &suffix, quiet, cwd);
    }
    if p.has("s") && !files.is_empty() {
        let mut out = String::new();
        for file in &files {
            let text = joined_text(std::slice::from_ref(file), stdin, cwd)?;
            out.push_str(&process(&mut cmds, &text, quiet)?);
        }
        return Ok(UtilOutput::ok(out));
    }
    let text = joined_text(&files, stdin, cwd)?;
    Ok(UtilOutput::ok(process(&mut cmds, &text, quiet)?))
}
