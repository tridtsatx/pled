//! Office read, build, and check jobs executed inside `pled-doc-worker`.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use base64::Engine as _;
use pled_harness_doc_types::office::{
    OfficeBuildRequest, OfficeBuildResult, OfficeCheckRequest, OfficeCheckResult, OfficeRequest,
    OfficeResult,
};

pub(crate) fn run_read(req: &OfficeRequest) -> Result<OfficeResult, String> {
    let bytes = read_bounded(&req.path, req.max_input_bytes)
        .map_err(|e| format!("cannot read file: {e}"))?;
    let markdown =
        pled_harness_office::read_to_markdown(&bytes, &req.ext).map_err(|e| e.to_string())?;
    Ok(clip(markdown, req.max_markdown_chars))
}

pub(crate) fn run_build(req: &OfficeBuildRequest) -> Result<OfficeBuildResult, String> {
    let source = read_xml_source(&req.input, req.max_input_bytes)?;
    let (bytes, diagnostics) =
        pled_harness_office::build_dsl(&source, req.format).map_err(|e| e.to_string())?;
    Ok(OfficeBuildResult {
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        diagnostics,
    })
}

pub(crate) fn run_check(req: &OfficeCheckRequest) -> Result<OfficeCheckResult, String> {
    let source = read_xml_source(&req.input, req.max_input_bytes)?;
    let parsed = pled_harness_office::parse_dsl(&source).map_err(|e| e.to_string())?;
    parsed.ensure_nothing_dropped().map_err(|e| e.to_string())?;
    Ok(OfficeCheckResult {
        root_name: parsed.doc.root_name().to_string(),
        diagnostics: parsed.diagnostics,
    })
}

fn read_xml_source(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_bounded(path, max_bytes)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    String::from_utf8(bytes)
        .map_err(|_| format!("cannot read {}: file is not valid UTF-8", path.display()))
}

fn read_bounded(path: &Path, cap: u64) -> std::io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    if meta.len() > cap {
        return Err(std::io::Error::other(format!(
            "file is {} bytes, over the {cap} byte limit",
            meta.len()
        )));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len().min(cap)).unwrap_or(0));
    file.take(cap.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(std::io::Error::other(format!(
            "file grew past the {cap} byte limit"
        )));
    }
    Ok(bytes)
}

fn clip(markdown: String, max_chars: usize) -> OfficeResult {
    let Some((end, _)) = markdown.char_indices().nth(max_chars) else {
        return OfficeResult {
            markdown,
            truncated: false,
        };
    };
    let prefix = &markdown[..end];
    let keep = match prefix.rfind('\n') {
        Some(nl) if nl > 0 => nl,
        _ => end,
    };
    OfficeResult {
        markdown: markdown[..keep].to_string(),
        truncated: true,
    }
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn markdown_is_cut_at_the_char_cap_on_a_line_break() {
        let text = "alpha\nbeta\ngamma\n".to_string();
        let cut = clip(text.clone(), 9);
        assert!(cut.truncated);
        assert_eq!(cut.markdown, "alpha");
        let whole = clip(text.clone(), 100);
        assert!(!whole.truncated);
        assert_eq!(whole.markdown, text);
        let line = clip("я".repeat(50), 10);
        assert!(line.truncated);
        assert_eq!(line.markdown.chars().count(), 10);
    }
}
