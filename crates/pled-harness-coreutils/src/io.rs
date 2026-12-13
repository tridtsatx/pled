//! Input helpers: files, stdin, and line splitting.

use std::path::{Path, PathBuf};

use crate::{MAX_INPUT_BYTES, UtilError};

pub(crate) fn resolve(cwd: &Path, name: &str) -> PathBuf {
    // Scripts (and models that learned on Unix) write `/dev/null`; Windows calls it `NUL`
    // and would otherwise look for `C:\dev\null`.
    if cfg!(windows) && name == "/dev/null" {
        return PathBuf::from("NUL");
    }
    let path = Path::new(name);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

/// `strerror`-style text of `error` (without the file name).
pub(crate) fn reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
        std::io::ErrorKind::AlreadyExists => "File exists".to_string(),
        std::io::ErrorKind::DirectoryNotEmpty => "Directory not empty".to_string(),
        std::io::ErrorKind::NotADirectory => "Not a directory".to_string(),
        std::io::ErrorKind::IsADirectory => "Is a directory".to_string(),
        _ => error.to_string(),
    }
}

pub(crate) fn io_error(name: &str, error: &std::io::Error) -> UtilError {
    UtilError::failed(format!("{name}: {}", reason(error)))
}

pub(crate) fn read_file(cwd: &Path, name: &str) -> Result<Vec<u8>, UtilError> {
    // A file the caller has open for this name (a shell's `/dev/fd/N`).
    if let Some(read) = crate::open_files::with_open(name, |file| read_stream(file, name)) {
        return read;
    }
    // Windows' `NUL` has no metadata to check (`Incorrect function`): it reads empty.
    if cfg!(windows) && name == "/dev/null" {
        return Ok(Vec::new());
    }
    let path = resolve(cwd, name);
    let meta = std::fs::metadata(&path).map_err(|e| io_error(name, &e))?;
    if meta.is_dir() {
        return Err(UtilError::failed(format!("{name}: Is a directory")));
    }
    if !meta.is_file() {
        // A device or a pipe (`/dev/null`, `<(cmd)`): read what it gives, up to the limit.
        let file = std::fs::File::open(&path).map_err(|e| io_error(name, &e))?;
        return read_stream(file, name);
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err(UtilError::failed(format!(
            "{name}: file too large ({} bytes, limit {MAX_INPUT_BYTES})",
            meta.len()
        )));
    }
    std::fs::read(&path).map_err(|e| io_error(name, &e))
}

/// What `file` gives (a device or a pipe), up to the limit; `name` is for errors.
pub(crate) fn read_stream(file: impl std::io::Read, name: &str) -> Result<Vec<u8>, UtilError> {
    let mut data = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(file, MAX_INPUT_BYTES + 1),
        &mut data,
    )
    .map_err(|e| io_error(name, &e))?;
    if data.len() as u64 > MAX_INPUT_BYTES {
        return Err(UtilError::failed(format!(
            "{name}: input too large (limit {MAX_INPUT_BYTES} bytes)"
        )));
    }
    Ok(data)
}

pub(crate) struct Input {
    /// File name as given, or `-` for stdin.
    pub name: String,
    pub data: Vec<u8>,
}

fn stdin_input(stdin: Option<&[u8]>) -> Result<Input, UtilError> {
    match stdin {
        Some(data) if data.len() as u64 <= MAX_INPUT_BYTES => Ok(Input {
            name: "-".to_string(),
            data: data.to_vec(),
        }),
        Some(_) => Err(UtilError::failed("standard input too large")),
        None => Err(UtilError::usage(
            "missing input: give a file operand or pipe data in",
        )),
    }
}

/// Read every operand (`-` is stdin); with no operands read stdin.
pub(crate) fn inputs(
    operands: &[String],
    stdin: Option<&[u8]>,
    cwd: &Path,
) -> Result<Vec<Input>, UtilError> {
    if operands.is_empty() {
        return Ok(vec![stdin_input(stdin)?]);
    }
    let mut out = Vec::new();
    for operand in operands {
        if operand == "-" {
            out.push(stdin_input(stdin)?);
        } else {
            out.push(Input {
                name: operand.clone(),
                data: read_file(cwd, operand)?,
            });
        }
    }
    Ok(out)
}

/// All inputs concatenated (a newline is inserted between files lacking one), as text.
pub(crate) fn joined_text(
    operands: &[String],
    stdin: Option<&[u8]>,
    cwd: &Path,
) -> Result<String, UtilError> {
    let mut bytes: Vec<u8> = Vec::new();
    for input in inputs(operands, stdin, cwd)? {
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(&input.data);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Lines of `text` split on `\n` only (a `\r` stays on its line); no trailing empty line.
pub(crate) fn text_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// Byte spans `(start, end)` of each line; `end` includes the `\n` when present.
pub(crate) fn line_spans(data: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (i, byte) in data.iter().enumerate() {
        if *byte == b'\n' {
            spans.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < data.len() {
        spans.push((start, data.len()));
    }
    spans
}

/// `text_lines` with one trailing `\r` removed from each line, for utilities that match
/// on the logical line (`grep`, `find -name` output): a CRLF file behaves like an LF one.
pub(crate) fn logical_lines(text: &str) -> Vec<&str> {
    text_lines(text)
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// Whether `text` starts with a UTF-8 byte order mark.
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}
