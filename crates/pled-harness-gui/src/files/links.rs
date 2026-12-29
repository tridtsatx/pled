//! Which text in a message names a file or a web page, and where a clicked link leads. Pure:
//! no IO. Whether a named path exists is the daemon's answer (`app::PathStats`); here a word only
//! qualifies to be asked about.

use std::ops::Range;

use pled_harness_i18n::t;

use crate::embed::{percent_decode, split_line};

pub use pled_harness_types::FILE_LINK_PREFIX;
/// Longest word taken for a path or a URL.
const MAX_TOKEN_BYTES: usize = 1024;
/// Characters a path in prose does not carry (globs, shell and markup syntax).
const NOT_IN_PATHS: &[char] = &[
    '*', '?', '<', '>', '|', '"', '`', '{', '}', '$', '(', ')', '[', ']', '=', ',', ';', '\'',
];
/// Opening punctuation around a bare word.
const LEADING: &[char] = &['(', '[', '{', '<', '"', '\'', '`'];
/// Closing punctuation after a bare word (a sentence's full stop included).
const TRAILING: &[char] = &[
    ')', ']', '}', '>', '"', '\'', '`', ',', '.', ';', ':', '!', '?',
];

/// What a stretch of text links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A path to ask the daemon about: `pled://file/` and any `:line` suffix removed. `pled` when the
    /// agent wrote it as a `pled://` link (it gets a card).
    File {
        path: String,
        pled: bool,
        line: Option<u32>,
    },
    /// An `http(s)://` URL written bare in the text.
    Web(String),
}

/// A stretch of a leaf's text that names a file or a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextLink {
    /// Bytes of the text the link covers.
    pub range: Range<usize>,
    pub target: LinkTarget,
}

/// The links a leaf's text holds: every inline-code span that is one path, and every bare word
/// that is a `pled://` link, a URL or looks like a path. `code_ranges` are the leaf's inline
/// code spans (sorted). In text order.
pub fn text_links(text: &str, code_ranges: &[Range<usize>]) -> Vec<TextLink> {
    let mut out = Vec::new();
    for range in code_ranges {
        let Some(slice) = text.get(range.clone()) else {
            continue;
        };
        let trimmed = slice.trim();
        let start = range.start + (slice.len() - slice.trim_start().len());
        out.extend(link_at(trimmed, start));
    }
    for (start, word) in words(text) {
        let end = start + word.len();
        if code_ranges
            .iter()
            .any(|code| code.start < end && start < code.end)
        {
            continue;
        }
        let (start, word) = trim_punctuation(start, word);
        out.extend(link_at(word, start));
    }
    out.sort_by_key(|link| link.range.start);
    out
}

/// The path a clicked link names: a `pled://` link, a `file://` URL, or a link without a
/// scheme (a path, absolute or relative). `None` for web, mail and other links, and anchors.
pub fn file_target(url: &str) -> Option<String> {
    file_position(url).map(|(path, _)| path)
}

/// Parse the location before decoding: `%23L7` belongs to the file name.
pub(crate) fn file_position(url: &str) -> Option<(String, Option<u32>)> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("file://") {
        let (raw, line) = split_line(rest);
        if raw.is_empty() {
            return None;
        }
        let raw = match raw.split_once('/') {
            Some((host, _)) if host.eq_ignore_ascii_case("localhost") => &raw[host.len()..],
            _ => raw,
        };
        // A drive needs the URL's leading slash removed; an authority is a UNC server.
        let path = if let Some(drive) = raw.strip_prefix('/').filter(|path| has_drive(path)) {
            percent_decode(drive)
        } else if raw.starts_with('/') || has_drive(raw) {
            percent_decode(raw)
        } else {
            format!("//{}", percent_decode(raw))
        };
        return Some((path, line));
    }
    let raw = match url.strip_prefix(FILE_LINK_PREFIX) {
        Some(path) => path.trim(),
        None if url.starts_with('#') || url.contains("://") || has_scheme(url) => return None,
        None => url,
    };
    let (path, line) = split_line(raw);
    (!path.is_empty()).then(|| (path.to_owned(), line))
}

fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

/// The daemon and client can be on different OSes: recognize the spelling, not the build target.
pub(crate) fn windows_path(path: &str) -> bool {
    has_drive(path)
        || path
            .strip_prefix("//")
            .or_else(|| path.strip_prefix(r"\\"))
            .and_then(|rest| rest.split_once(['/', '\\']))
            .is_some_and(|(host, share)| !host.is_empty() && !share.is_empty())
}

/// What a file is shown as, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Pdf,
    Docx,
    Pptx,
    Xlsx,
    Image,
    Video,
    Audio,
    Html,
}

pub fn file_kind(path: &str) -> FileKind {
    let name = file_name(path);
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => FileKind::Pdf,
        "docx" => FileKind::Docx,
        "pptx" => FileKind::Pptx,
        "xlsx" | "xls" | "ods" => FileKind::Xlsx,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" => FileKind::Image,
        "mp4" | "webm" | "mov" | "mkv" | "m4v" | "avi" => FileKind::Video,
        "wav" | "mp3" | "ogg" | "flac" | "m4a" | "opus" => FileKind::Audio,
        "html" | "htm" | "xhtml" => FileKind::Html,
        _ => FileKind::Text,
    }
}

/// Whether `path` names a PDF/Office file that `Request::ReadPath` converts to a sandboxed
/// Markdown preview via `pled-harness-docworker`.
pub fn is_document_preview_path(path: &str) -> bool {
    let ext = file_name(path)
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("pdf" | "docx" | "pptx" | "xlsx"))
}

/// The last component of `path` (the whole path when it has none).
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

/// Whether `path`'s extension names a Markdown document (rendered with a Source toggle in the rail).
pub fn is_markdown_path(path: &str) -> bool {
    let ext = file_name(path)
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("md" | "markdown" | "mdx" | "mkd"))
}

/// `file://` URL of an absolute local path, as plain ASCII: reserved and non-ASCII characters
/// are percent-encoded.
pub fn file_url(path: &str) -> String {
    let mut url = String::with_capacity(path.len() + 8);
    let path = path.replace('\\', "/");
    // `//server/share/x` (a UNC path) is `file://server/share/x`; `C:/x` is `file:///C:/x` (the
    // URL path starts with a slash); `/x` already has one.
    url.push_str(if path.starts_with("//") {
        "file:"
    } else if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    // Escape literal colons except a drive prefix: a trailing `:42` otherwise becomes a line.
    for (index, byte) in path.bytes().enumerate() {
        if byte.is_ascii_alphanumeric()
            || b"-._~!$&'()*+,;=@/".contains(&byte)
            || (byte == b':' && index == 1 && has_drive(&path))
        {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// `http://` or `https://`.
pub fn is_web(url: &str) -> bool {
    let head = |prefix: &str| {
        url.get(..prefix.len())
            .is_some_and(|got| got.eq_ignore_ascii_case(prefix))
    };
    head("http://") || head("https://")
}

/// The URL names the machine it is opened on: `localhost`, a loopback or unspecified address.
pub fn is_loopback(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = if let Some(v6) = host_port.strip_prefix('[') {
        v6.split(']').next().unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host.starts_with("127.")
        || host == "0.0.0.0"
        || host == "::1"
}

/// Why `url` cannot be previewed from this window, or `None` when it can: web pages and local
/// HTML files only, and a remote window cannot shoot the host's files or the host's own
/// addresses (this computer's browser would reach this computer).
pub fn preview_blocked(url: &str, remote: bool) -> Option<String> {
    let file = url.starts_with("file://");
    if !file && !is_web(url) {
        return Some(t!("transcript-preview-blocked-not-web"));
    }
    if remote && file {
        return Some(t!("transcript-preview-blocked-remote-file"));
    }
    if remote && is_loopback(url) {
        return Some(t!("transcript-preview-blocked-remote-loopback"));
    }
    None
}

fn link_at(word: &str, start: usize) -> Option<TextLink> {
    if word.is_empty() || word.len() > MAX_TOKEN_BYTES {
        return None;
    }
    let range = start..start + word.len();
    if is_web(word) {
        let bare = !word
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '"' || ch == '`');
        return (bare && word.len() > "https://".len()).then(|| TextLink {
            range,
            target: LinkTarget::Web(word.to_owned()),
        });
    }
    let pled = word.starts_with(FILE_LINK_PREFIX);
    if !pled && !word.starts_with("file://") && !looks_like_path(word) {
        return None;
    }
    let (path, line) = file_position(word)?;
    Some(TextLink {
        range,
        target: LinkTarget::File { path, pled, line },
    })
}

/// A word worth asking the daemon about: rooted (`/`, `~/`, `./`, `../`), holding a `/`, or a
/// file name with an extension (`Cargo.toml`, `.env`). Not a URL, a flag or a glob.
pub fn looks_like_path(word: &str) -> bool {
    let windows = windows_path(word);
    if word.contains("://")
        || word.starts_with('-')
        || (!windows && word.starts_with("//"))
        || word.chars().any(|ch| {
            ch.is_control()
                || NOT_IN_PATHS.contains(&ch)
                || (!windows && (ch.is_whitespace() || ch == '\\'))
        })
    {
        return false;
    }
    let (path, _) = split_line(word);
    if !path.chars().any(char::is_alphanumeric) {
        return false;
    }
    if windows || path.contains('/') {
        return true;
    }
    let Some((stem, ext)) = path.rsplit_once('.') else {
        return false;
    };
    // `e.g`, `v1.2` and `3.14` are not file names; a dotfile (`.env`) is.
    !(stem.len() == 1 && ext.len() == 1)
        && (1..=12).contains(&ext.len())
        && ext.chars().all(|ch| ch.is_ascii_alphanumeric())
        && ext.chars().any(|ch| ch.is_ascii_alphabetic())
}

/// `mailto:`, `tel:`, `data:`…: letters, a colon, and not a `name:12` line suffix.
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(head, tail)| {
        head.len() > 1
            && head.chars().all(|ch| ch.is_ascii_alphabetic())
            && !tail.starts_with(|ch: char| ch.is_ascii_digit())
    })
}

/// Whitespace-separated words with their byte offsets.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (ix, ch) in text.char_indices() {
        match (ch.is_whitespace(), start) {
            (true, Some(begin)) => {
                out.push((begin, &text[begin..ix]));
                start = None;
            }
            (false, None) => start = Some(ix),
            (true, None) | (false, Some(_)) => {}
        }
    }
    if let Some(begin) = start {
        out.push((begin, &text[begin..]));
    }
    out
}

/// `word` without the punctuation around it. A closing bracket that closes one the word
/// itself opens stays (`https://en.wikipedia.org/wiki/Rust_(language)`); one it does not
/// open goes (`(see https://example.com/a)`).
fn trim_punctuation(start: usize, word: &str) -> (usize, &str) {
    let trimmed = word.trim_start_matches(LEADING);
    let start = start + (word.len() - trimmed.len());
    let mut end = trimmed.len();
    while let Some(last) = trimmed[..end].chars().next_back() {
        if !TRAILING.contains(&last) || closes_own_bracket(&trimmed[..end], last) {
            break;
        }
        end -= last.len_utf8();
    }
    (start, &trimmed[..end])
}

/// `last`, the final character of `text`, closes a bracket that `text` opened.
fn closes_own_bracket(text: &str, last: char) -> bool {
    let open = match last {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return false,
    };
    text.matches(open).count() >= text.matches(last).count()
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod links_tests;
