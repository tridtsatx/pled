//! `Request::StatPaths` and `Request::ReadPath`: the files a conversation names, looked at by a
//! client (the GUI's file cards and file viewer).
//!
//! Which paths are served, by who asks ([`Caller`]):
//! * Never a secret: what `pled_harness_risk::is_protected_read` calls one (credential stores, `.env`,
//!   keys, Pled Harness's own auth files), judged on the path as written and on where it resolves, so
//!   a symlink to a secret is one. The read tool asks before it reads such a file; a direct
//!   read has no one to ask, so it is refused.
//! * A paired device ([`Caller::Remote`]): only what lies inside the session's folder, after
//!   symlinks. The device's user sees the project the session works on, not the host's disk;
//!   anything else goes through the agent and its permission rules.
//! * The machine's own user ([`Caller::Local`]): anything else they can read.
//!
//! Cost: one bounded window per page (at most `MAX_TOOL_OUTPUT_PAGE_BYTES`), one image
//! decode at a time (the attachment pipeline's byte, dimension and pixel limits), at most
//! [`MAX_DIR_ENTRIES`] entries per listing, [`MAX_COUNTED_ENTRIES`] counted per folder stat.
//! All IO runs on a blocking thread; nothing is kept between requests.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use base64::prelude::*;
use pled_harness_image::prepare::{MAX_INPUT_BYTES, PrepareError, prepare};
use pled_harness_types::output_page::{PageCut, cut_page, page_size};
use pled_harness_types::{
    DirEntry, MAX_COUNTED_ENTRIES, MAX_DIR_ENTRIES, MAX_STAT_PATHS, MAX_TOOL_OUTPUT_PAGE_BYTES,
    PathKind, PathPage, PathStat, TOOL_OUTPUT_PAGE_BYTES,
};

use crate::tool_output::{read_len, whole_lines, window_start};

/// Who asks: decides which paths are served (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// A client on this machine.
    Local,
    /// A paired device through the relay.
    Remote,
}

/// The existing, served paths among `paths`, resolved against `cwd`.
pub(crate) async fn stat_paths(cwd: PathBuf, paths: Vec<String>, caller: Caller) -> Vec<PathStat> {
    tokio::task::spawn_blocking(move || {
        paths
            .iter()
            .take(MAX_STAT_PATHS)
            .filter_map(|asked| stat_one(&cwd, asked, caller))
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// One page of the file at `path`, a prepared image, or the folder's first entries.
pub(crate) async fn read_path(
    cwd: PathBuf,
    path: String,
    offset: u64,
    max_bytes: u32,
    image: bool,
    caller: Caller,
) -> Result<PathPage, String> {
    // Limit peak decode memory across devices, even if a client disconnects mid-read.
    static DECODE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = if image {
        Some(DECODE.acquire().await.map_err(|error| error.to_string())?)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read_blocking(&cwd, &path, offset, max_bytes, image, caller)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// `pled://file/` / `file://` stripped, `~/` expanded, a relative path joined to `cwd`.
/// Windows: `/c/...` is read as `C:\...` and separators are native, so a path the
/// model wrote in either style resolves.
pub(crate) fn resolve(cwd: &Path, asked: &str) -> PathBuf {
    let raw = asked.trim();
    let raw = raw
        .strip_prefix(pled_harness_types::FILE_LINK_PREFIX)
        .or_else(|| raw.strip_prefix("file://localhost"))
        .or_else(|| raw.strip_prefix("file://"))
        .unwrap_or(raw);
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest);
    }
    pled_harness_types::resolve_model_path(cwd, raw, cfg!(windows))
}

/// Where `asked` resolves when it exists and `caller` may look at it; `Err` says why not.
pub(crate) fn served(cwd: &Path, asked: &str, caller: Caller) -> Result<PathBuf, String> {
    let full = resolve(cwd, asked);
    let canonical = full
        .canonicalize()
        .map_err(|_| format!("{} does not exist", full.display()))?;
    if pled_harness_risk::is_protected_read(&full.to_string_lossy())
        || pled_harness_risk::is_protected_read(&canonical.to_string_lossy())
    {
        return Err(format!("{} holds secrets; it is not shown", full.display()));
    }
    match caller {
        Caller::Local => {}
        Caller::Remote => {
            let root = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
            if !canonical.starts_with(&root) {
                return Err(format!(
                    "{} is outside the session's folder; a paired device sees only that",
                    full.display()
                ));
            }
        }
    }
    Ok(canonical)
}

/// `path` as a client gets it. Windows' `canonicalize` answers `\\?\C:\x`; a client builds
/// `file://` URLs and shows names from this, and neither takes the verbatim prefix (the URL
/// would name a host `?`, a browser opens nothing). Reading goes on with the verbatim path.
fn shown(path: &Path) -> String {
    pled_harness_types::strip_verbatim(path.to_string_lossy().into_owned())
}

fn stat_one(cwd: &Path, asked: &str, caller: Caller) -> Option<PathStat> {
    let path = served(cwd, asked, caller).ok()?;
    let meta = std::fs::metadata(&path).ok()?;
    let (kind, bytes, entries, entries_capped) = if meta.is_dir() {
        let counted = std::fs::read_dir(&path)
            .map(|dir| dir.take(MAX_COUNTED_ENTRIES as usize + 1).count())
            .unwrap_or(0);
        let capped = counted > MAX_COUNTED_ENTRIES as usize;
        let entries = u32::try_from(counted.min(MAX_COUNTED_ENTRIES as usize)).unwrap_or(0);
        (PathKind::Dir, 0, entries, capped)
    } else if meta.is_file() {
        (PathKind::File, meta.len(), 0, false)
    } else {
        return None;
    };
    Some(PathStat {
        asked: asked.to_owned(),
        path: shown(&path),
        kind,
        bytes,
        entries,
        entries_capped,
    })
}

fn read_blocking(
    cwd: &Path,
    asked: &str,
    offset: u64,
    max_bytes: u32,
    image: bool,
    caller: Caller,
) -> Result<PathPage, String> {
    let path = served(cwd, asked, caller)?;
    let shown_path = shown(&path);
    if path.is_dir() {
        let (entries, more_entries) = list_dir(&path).map_err(|error| error.to_string())?;
        return Ok(PathPage {
            asked: asked.to_owned(),
            path: shown_path,
            kind: PathKind::Dir,
            offset: 0,
            next: None,
            total_bytes: 0,
            text: String::new(),
            binary: false,
            image_base64: None,
            entries,
            more_entries,
        });
    }
    if image {
        let (image_base64, total_bytes) = read_image(&path)?;
        return Ok(PathPage {
            asked: asked.to_owned(),
            path: shown_path,
            kind: PathKind::File,
            offset: 0,
            next: None,
            total_bytes,
            text: String::new(),
            binary: true,
            image_base64: Some(image_base64),
            entries: Vec::new(),
            more_entries: false,
        });
    }
    let size = page_size(
        max_bytes,
        TOOL_OUTPUT_PAGE_BYTES,
        MAX_TOOL_OUTPUT_PAGE_BYTES,
    );
    if let Some(ext) = preview_doc_ext(&path) {
        let (text, total_bytes) = read_document_preview(&path, ext, size, &shown_path)?;
        return Ok(PathPage {
            asked: asked.to_owned(),
            path: shown_path,
            kind: PathKind::File,
            offset: 0,
            next: None,
            total_bytes,
            text,
            binary: false,
            image_base64: None,
            entries: Vec::new(),
            more_entries: false,
        });
    }
    let (window, from, total) =
        read_window(&path, offset, size).map_err(|error| error.to_string())?;
    let (window, from) = whole_lines(&window, from, offset);
    let PageCut {
        start,
        skip,
        len,
        next,
    } = cut_page(window, from, total);
    let body = &window[skip..skip + len];
    let binary = body.contains(&0);
    Ok(PathPage {
        asked: asked.to_owned(),
        path: shown_path,
        kind: PathKind::File,
        offset: start,
        next: if binary { None } else { next },
        total_bytes: total,
        text: if binary {
            String::new()
        } else {
            String::from_utf8_lossy(body).into_owned()
        },
        binary,
        image_base64: None,
        entries: Vec::new(),
        more_entries: false,
    })
}

/// `path` has passed `served`. Cap the read itself too: the file can grow after the stat.
fn read_image(path: &Path) -> Result<(String, u64), String> {
    let meta = path.metadata().map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err(PrepareError::Unsupported.to_string());
    }
    if meta.len() > MAX_INPUT_BYTES as u64 {
        return Err(PrepareError::InputTooLarge {
            size: usize::try_from(meta.len()).unwrap_or(usize::MAX),
            limit: MAX_INPUT_BYTES,
        }
        .to_string());
    }
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut raw = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|error| error.to_string())?;
    let preview = prepare(&raw).map_err(|error| error.to_string())?;
    Ok((BASE64_STANDARD.encode(preview.bytes), raw.len() as u64))
}

fn preview_doc_ext(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" | "docx" | "pptx" | "xlsx" => Some(ext),
        _ => None,
    }
}

/// Extract a bounded markdown preview for PDF/Office documents exclusively through
/// the sandboxed `pled doc-worker` child process (never parsed in the daemon).
fn read_document_preview(
    path: &Path,
    ext: String,
    max_bytes: usize,
    shown_path: &str,
) -> Result<(String, u64), String> {
    let meta = path.metadata().map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".to_string());
    }
    let max_chars = max_bytes.clamp(512, MAX_TOOL_OUTPUT_PAGE_BYTES as usize);
    let (mut text, truncated) = if ext == "pdf" {
        read_pdf_preview(path, max_chars, shown_path)?
    } else {
        let mut req = pled_harness_docworker::OfficeRequest::new(path.to_path_buf(), ext);
        req.max_markdown_chars =
            max_chars.min(pled_harness_docworker::limits::MAX_OFFICE_MARKDOWN_CHARS);
        let res = pled_harness_docworker::run_office(
            req,
            pled_harness_docworker::WorkerLimits::default(),
        )
        .map_err(|error| format!("cannot preview document {shown_path}: {error}"))?;
        (res.markdown, res.truncated)
    };
    if text.len() > max_chars {
        let mut cut = max_chars;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n\n[Preview truncated]");
    } else if truncated {
        text.push_str("\n\n[Preview truncated]");
    }
    Ok((text, meta.len()))
}

fn read_pdf_preview(
    path: &Path,
    max_chars: usize,
    shown_path: &str,
) -> Result<(String, bool), String> {
    let payload = serde_json::json!({
        "job": {
            "kind": "pdf",
            "path": path,
            "mode": "markdown",
            "render_scanned": false,
            "limits": {
                "max_markdown_chars": max_chars,
            },
        },
        "limits": pled_harness_docworker::WorkerLimits::default(),
    });
    let doc_req: pled_harness_docworker::DocRequest = serde_json::from_value(payload)
        .map_err(|error| format!("cannot build pdf preview request for {shown_path}: {error}"))?;
    let response = pled_harness_docworker::run_worker(&doc_req)
        .map_err(|error| format!("cannot preview document {shown_path}: {error}"))?;
    let value = serde_json::to_value(response)
        .map_err(|error| format!("cannot decode pdf preview for {shown_path}: {error}"))?;
    let markdown_obj = value
        .get("pdf")
        .and_then(|pdf| pdf.get("markdown"))
        .ok_or_else(|| format!("unexpected pdf preview response for {shown_path}"))?;
    let markdown = markdown_obj
        .get("markdown")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string();
    let truncated = markdown_obj
        .get("truncated_chars")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
        || markdown_obj
            .get("truncated_pages")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
    Ok((markdown, truncated))
}

/// The window a page is cut from, where it starts and the file's size.
fn read_window(path: &Path, offset: u64, size: usize) -> std::io::Result<(Vec<u8>, u64, u64)> {
    let pre_meta = std::fs::metadata(path)?;
    if !pre_meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let total = meta.len();
    let from = window_start(offset, total, size).min(total);
    file.seek(SeekFrom::Start(from))?;
    let mut window = Vec::with_capacity(read_len(offset, size).min(total as usize));
    file.take(read_len(offset, size) as u64)
        .read_to_end(&mut window)?;
    Ok((window, from, total))
}

/// Folders first, then by name; at most [`MAX_DIR_ENTRIES`], and whether there were more. Up to
/// [`MAX_COUNTED_ENTRIES`] names are sorted; a fuller folder lists the first ones read.
fn list_dir(path: &Path) -> std::io::Result<(Vec<DirEntry>, bool)> {
    let mut entries: Vec<DirEntry> = Vec::new();
    let mut more = false;
    for (ix, entry) in std::fs::read_dir(path)?.enumerate() {
        if ix >= MAX_COUNTED_ENTRIES as usize {
            more = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        entries.push(DirEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            dir,
            bytes: 0,
        });
    }
    // NTFS matches names case-insensitively: sort that way there so `README`
    // does not come before `a.rs`.
    entries.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            if pled_harness_types::dir_names_fold_case() {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.name.cmp(&b.name))
            } else {
                a.name.cmp(&b.name)
            }
        })
    });
    if entries.len() > MAX_DIR_ENTRIES {
        entries.truncate(MAX_DIR_ENTRIES);
        more = true;
    }
    // Sizes only for what is listed: one stat per shown entry.
    for entry in entries.iter_mut().filter(|entry| !entry.dir) {
        entry.bytes = std::fs::metadata(path.join(&entry.name)).map_or(0, |meta| meta.len());
    }
    Ok((entries, more))
}

#[cfg(test)]
#[path = "path_read_tests.rs"]
mod path_read_tests;
