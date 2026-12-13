//! Links the markdown itself does not carry: paths that exist (the owner resolved them through
//! the daemon and handed over [`PathLinks`]), `pled://` links to them, and bare web URLs. They
//! are found in a leaf's text on the draw path (a scan of text being laid out anyway); nothing
//! here touches the disk.

use std::collections::HashMap;
use std::ops::Range;

use gpui::{HighlightStyle, SharedString, UnderlineStyle, combine_highlights, px};

use super::model::PreparedLink;
use super::render::InlineStyleData;
use crate::files::links::{LinkTarget, text_links};
use crate::theme::Theme;

/// Paths a message names that exist: the path as written → the link a click follows.
pub type PathLinks = HashMap<String, SharedString>;

/// `data` with the links of [`text_links`] added where they lead somewhere and do not overlap
/// a markdown link: styled like one (inside inline code, underlined only).
pub(crate) fn add_text_links(
    mut data: InlineStyleData,
    paths: &PathLinks,
    theme: &Theme,
) -> InlineStyleData {
    let found = text_links(&data.text, &data.code_ranges);
    if found.is_empty() {
        return data;
    }
    let mut styles: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for link in found {
        let url = match link.target {
            LinkTarget::File { path, line, .. } => {
                let Some(url) = paths.get(&path) else {
                    continue;
                };
                match line {
                    Some(line) => SharedString::from(format!("{url}#L{line}")),
                    None => url.clone(),
                }
            }
            LinkTarget::Web(url) => SharedString::from(url),
        };
        let range = link.range;
        if data
            .links
            .iter()
            .any(|known| known.range.start < range.end && range.start < known.range.end)
        {
            continue;
        }
        let in_code = data
            .code_ranges
            .iter()
            .any(|code| code.start <= range.start && range.end <= code.end);
        styles.push((
            range.clone(),
            HighlightStyle {
                color: (!in_code).then_some(theme.accent_text),
                underline: Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(theme.accent_text.opacity(0.45)),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            },
        ));
        data.links.push(PreparedLink { range, url });
    }
    if styles.is_empty() {
        return data;
    }
    data.links.sort_by_key(|link| link.range.start);
    data.highlights = combine_highlights(std::mem::take(&mut data.highlights), styles).collect();
    data
}
