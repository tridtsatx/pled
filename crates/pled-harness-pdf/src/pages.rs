//! 1-based PDF page range parsing and capping (e.g. `"1-5,8"`, `"10-"`).

use std::collections::BTreeSet;

use crate::PdfError;

#[cfg(test)]
#[path = "pages_tests.rs"]
mod pages_tests;

/// Resolved page selection for a document of known length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSelection {
    /// 1-based page numbers in ascending order.
    pub pages: Vec<u32>,
    /// True when the requested (or default) selection was cut by `max_pages`.
    pub truncated: bool,
    /// Suggested next 1-based page to continue from, when more pages follow.
    pub next_page: Option<u32>,
}

/// Parse an optional 1-based page specification against `total_pages`, capping at `max_pages`.
///
/// - `spec = None` (or whitespace-only): selects `1..=min(total_pages, default_pages)`
///   capped by `max_pages`.
/// - `spec = Some("1-5,8")`: comma-separated single pages (`"8"`), closed ranges
///   (`"1-5"`), or open-ended ranges (`"10-"` meaning `10..=total_pages`).
/// - Ranges that partially extend past `total_pages` are clamped; a spec with zero pages
///   within `1..=total_pages` fails with [`PdfError::InvalidPageSpec`].
pub fn resolve_pages(
    spec: Option<&str>,
    total_pages: u32,
    default_pages: usize,
    max_pages: usize,
) -> Result<PageSelection, PdfError> {
    if total_pages == 0 {
        return Err(PdfError::InvalidPdf("document has 0 pages".to_string()));
    }
    let cap = max_pages.max(1);
    let trimmed = spec.map(str::trim).filter(|s| !s.is_empty());

    let Some(spec) = trimmed else {
        let take = (default_pages.max(1)).min(cap).min(total_pages as usize);
        let pages: Vec<u32> = (1..=(take as u32)).collect();
        let last = *pages.last().unwrap_or(&0);
        let more = last < total_pages;
        return Ok(PageSelection {
            pages,
            truncated: more,
            next_page: more.then_some(last + 1),
        });
    };

    let mut chosen = BTreeSet::new();
    let mut hit_cap = false;
    let mut first_omitted: Option<u32> = None;

    for raw_part in spec.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err(PdfError::InvalidPageSpec(format!(
                "empty segment in {spec:?}; expected values like \"1-5,8\""
            )));
        }
        let (start, end) = parse_segment(part, total_pages)?;
        if start > total_pages {
            continue;
        }
        let clamped_end = end.min(total_pages);
        for page in start..=clamped_end {
            if chosen.contains(&page) {
                continue;
            }
            if chosen.len() >= cap {
                hit_cap = true;
                first_omitted = Some(match first_omitted {
                    Some(prev) => prev.min(page),
                    None => page,
                });
                break;
            }
            chosen.insert(page);
        }
    }

    if chosen.is_empty() {
        return Err(PdfError::InvalidPageSpec(format!(
            "requested pages {spec:?} are outside document range 1-{total_pages}"
        )));
    }

    let pages: Vec<u32> = chosen.into_iter().collect();
    let next_page = if hit_cap {
        first_omitted
    } else {
        let last = *pages.last().unwrap_or(&0);
        (last < total_pages).then_some(last + 1)
    };

    Ok(PageSelection {
        pages,
        truncated: hit_cap,
        next_page,
    })
}

fn parse_segment(part: &str, total_pages: u32) -> Result<(u32, u32), PdfError> {
    if let Some((a, b)) = part.split_once('-') {
        let start = parse_page_num(a.trim(), part)?;
        let end = if b.trim().is_empty() {
            total_pages
        } else {
            parse_page_num(b.trim(), part)?
        };
        if start > end {
            return Err(PdfError::InvalidPageSpec(format!(
                "reversed page range {part:?}: start {start} > end {end}"
            )));
        }
        Ok((start, end))
    } else {
        let page = parse_page_num(part, part)?;
        Ok((page, page))
    }
}

fn parse_page_num(raw: &str, segment: &str) -> Result<u32, PdfError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PdfError::InvalidPageSpec(format!(
            "invalid page token {segment:?}; expected 1-based page numbers like \"1-5,8\""
        )));
    }
    let page: u32 = raw.parse().map_err(|_| {
        PdfError::InvalidPageSpec(format!("page number out of range in {segment:?}"))
    })?;
    if page == 0 {
        return Err(PdfError::InvalidPageSpec(
            "page numbers are 1-based (page 0 is invalid)".to_string(),
        ));
    }
    Ok(page)
}

/// Format a sorted non-empty slice of 1-based pages compactly, e.g. `"1-5,8"`.
pub fn format_page_list(pages: &[u32]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < pages.len() {
        if !out.is_empty() {
            out.push(',');
        }
        let start = pages[i];
        let mut end = start;
        while i + 1 < pages.len() && pages[i + 1] == end.saturating_add(1) {
            i += 1;
            end = pages[i];
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}-{end}"));
        }
        i += 1;
    }
    out
}

/// Parse an embedded image placeholder id like `"p3#2"` into `(page, index)`.
pub fn parse_image_id(id: &str) -> Result<(u32, u32), PdfError> {
    let trimmed = id.trim();
    let rest = trimmed
        .strip_prefix('p')
        .or_else(|| trimmed.strip_prefix('P'))
        .ok_or_else(|| PdfError::InvalidImageId(id.to_string()))?;
    let (page_s, idx_s) = rest
        .split_once('#')
        .ok_or_else(|| PdfError::InvalidImageId(id.to_string()))?;
    if page_s.is_empty()
        || idx_s.is_empty()
        || !page_s.bytes().all(|b| b.is_ascii_digit())
        || !idx_s.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(PdfError::InvalidImageId(id.to_string()));
    }
    let page: u32 = page_s
        .parse()
        .map_err(|_| PdfError::InvalidImageId(id.to_string()))?;
    let idx: u32 = idx_s
        .parse()
        .map_err(|_| PdfError::InvalidImageId(id.to_string()))?;
    if page == 0 || idx == 0 {
        return Err(PdfError::InvalidImageId(id.to_string()));
    }
    Ok((page, idx))
}
