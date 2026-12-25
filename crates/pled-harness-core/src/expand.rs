//! Expansion of `@` file references for user messages (prompt-input feature 2).
//!
//! When a `Request::UserMessage` arrives, `@path` tokens are resolved relative to
//! the session `cwd` and their contents attached to what the model sees.
//! References are bounded per spec §6.4 (`tool_output_cap_chars`, 16K chars default).
//! Non-existent, outside-cwd, or unreadable references remain plain text and never fail the turn.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pled_harness_types::{escape_attr, truncate_head_tail, truncation_marker};

#[cfg(test)]
#[path = "expand_tests.rs"]
mod expand_tests;

/// Checks if a file path is a supported image extension.
pub fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".bmp")
}

/// Expands `@path` references in `text` against `cwd`, returning the message text
/// that the model will receive.
pub fn expand_user_message(text: &str, cwd: &Path, cap_chars: usize) -> String {
    let refs = pled_harness_types::at_ref::parse_references(text);
    if refs.is_empty() {
        return text.to_string();
    }

    let canonical_cwd = match cwd.canonicalize() {
        Ok(c) => c,
        Err(_) => return text.to_string(),
    };

    let mut attachments = Vec::new();

    for r in &refs {
        let target_path = cwd.join(&r.path);
        if !target_path.exists() || !target_path.is_file() {
            continue;
        }

        let canonical_target = match target_path.canonicalize() {
            Ok(c) => c,
            Err(_) => continue,
        };

        // Must be within session cwd (prevent directory traversal).
        if !canonical_target.starts_with(&canonical_cwd) {
            continue;
        }

        // Never inline secret files or own credential files via `@path`.
        let target_str = target_path.to_string_lossy();
        let canonical_str = canonical_target.to_string_lossy();
        if pled_harness_risk::is_protected_read(&r.path)
            || pled_harness_risk::is_protected_read(&target_str)
            || pled_harness_risk::is_protected_read(&canonical_str)
            || pled_harness_risk::is_never_attachable(&r.path)
            || pled_harness_risk::is_never_attachable(&target_str)
            || pled_harness_risk::is_never_attachable(&canonical_str)
        {
            continue;
        }

        let meta = match std::fs::metadata(&canonical_target) {
            Ok(meta) if meta.is_file() => meta,
            _ => continue,
        };

        if is_image_path(&r.path) {
            // Per spec §18.5, model vision is not supported in v1; image preview metadata is attached.
            attachments.push(format!(
                "<attachment path=\"{}\">\n[image file: {} ({} bytes)]\n</attachment>",
                escape_attr(&r.path),
                escape_attr(&r.path),
                meta.len()
            ));
            continue;
        }

        let bounded = match read_bounded(&canonical_target, cap_chars) {
            Ok(Some(b)) => b,
            // Binary or unreadable: stays plain text.
            Ok(None) | Err(_) => continue,
        };
        attachments.push(format!(
            "<attachment path=\"{}\">\n{bounded}\n</attachment>",
            escape_attr(&r.path)
        ));
    }

    if attachments.is_empty() {
        text.to_string()
    } else {
        let mut out = text.to_string();
        for att in attachments {
            out.push_str("\n\n");
            out.push_str(&att);
        }
        out
    }
}

/// Bytes sniffed for a NUL to call a file binary.
const BINARY_SNIFF_BYTES: usize = 8192;
/// Streaming read granularity when counting characters.
const COUNT_CHUNK_BYTES: usize = 64 * 1024;

/// Reads `path` as lossy UTF-8 bounded to `cap` characters, in memory proportional
/// to `cap` whatever the file size. The result equals `truncate_head_tail` over the
/// whole lossy text. `None` for a binary file (NUL in the first 8 KiB).
fn read_bounded(path: &Path, cap: usize) -> std::io::Result<Option<String>> {
    let pre_meta = std::fs::metadata(path)?;
    if !pre_meta.is_file() {
        return Ok(None);
    }
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(None);
    }
    let len = meta.len();
    // A char is at most 4 bytes, so a file this small may still fit the cap.
    let whole_limit = (cap as u64).saturating_mul(4).saturating_add(4);
    if len <= whole_limit.max(BINARY_SNIFF_BYTES as u64) {
        let mut bytes = Vec::new();
        file.take(len.max(BINARY_SNIFF_BYTES as u64) + 1)
            .read_to_end(&mut bytes)?;
        if bytes[..bytes.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
            return Ok(None);
        }
        return Ok(Some(truncate_head_tail(
            &String::from_utf8_lossy(&bytes),
            cap,
        )));
    }
    // Over 4 * cap bytes: more than `cap` chars, so the cut is certain.
    if cap == 0 {
        return Ok(Some(String::new()));
    }
    let head_len = cap * 2 / 3;
    let tail_len = cap - head_len;
    let head_bytes = head_len.saturating_mul(4).saturating_add(4);
    let mut buf = Vec::new();
    (&mut file)
        .take(head_bytes.max(BINARY_SNIFF_BYTES) as u64)
        .read_to_end(&mut buf)?;
    if buf[..buf.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
        return Ok(None);
    }
    let head: String = String::from_utf8_lossy(&buf)
        .chars()
        .take(head_len)
        .collect();

    let total = count_lossy_chars(&mut file)?;
    if total <= cap {
        // The file shrank between metadata and read; nothing to cut.
        file.seek(SeekFrom::Start(0))?;
        let mut all = Vec::new();
        file.take(whole_limit).read_to_end(&mut all)?;
        return Ok(Some(truncate_head_tail(
            &String::from_utf8_lossy(&all),
            cap,
        )));
    }

    let tail_bytes = (tail_len as u64)
        .saturating_mul(4)
        .saturating_add(4)
        .min(len);
    file.seek(SeekFrom::Start(len - tail_bytes))?;
    buf.clear();
    file.take(tail_bytes).read_to_end(&mut buf)?;
    // Start on a char boundary: skip the continuation bytes of a split char.
    let skip = buf
        .iter()
        .take(3)
        .take_while(|b| (**b & 0xC0) == 0x80)
        .count();
    let tail_text = String::from_utf8_lossy(&buf[skip..]);
    let skip_chars = tail_text.chars().count().saturating_sub(tail_len);
    let tail: String = tail_text.chars().skip(skip_chars).collect();

    let mut out = head;
    out.push_str(&truncation_marker(total - cap, cap));
    out.push_str(&tail);
    Ok(Some(out))
}

/// Number of chars `String::from_utf8_lossy` would yield for the whole file,
/// counted in fixed-size chunks.
fn count_lossy_chars(file: &mut std::fs::File) -> std::io::Result<usize> {
    file.seek(SeekFrom::Start(0))?;
    let mut total = 0;
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; COUNT_CHUNK_BYTES];
    loop {
        let n = file.read(&mut chunk)?;
        let eof = n == 0;
        pending.extend_from_slice(&chunk[..n]);
        let mut keep = 0;
        let mut chunks = pending.utf8_chunks().peekable();
        while let Some(c) = chunks.next() {
            total += c.valid().chars().count();
            let invalid = c.invalid().len();
            if invalid == 0 {
                continue;
            }
            if !eof && chunks.peek().is_none() && invalid < 4 {
                // Maybe a char split by the chunk edge: decode it with the next read.
                keep = invalid;
            } else {
                total += 1;
            }
        }
        let drop_to = pending.len() - keep;
        pending.drain(..drop_to);
        if eof {
            return Ok(total);
        }
    }
}
