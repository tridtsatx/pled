//! The files and pages an answer names: which paths it mentions (asked about once per answer
//! version, through `AppModel::resolve_paths`), the links its text gets once the daemon said
//! which exist, and the strip under it (file cards, web links with Preview).
//!
//! Owner: `TranscriptView::file_links`, one entry per live answer, dropped with the answer's
//! markdown view. A streaming answer is not scanned: its text is still changing.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{Context, SharedString};

use super::model::TimelineEntryKind;
use super::view::TranscriptView;
use crate::app::AppModel;
use crate::files::cards::{FileCard, MAX_CARDS, MAX_WEB_LINKS};
use crate::files::links::{LinkTarget, file_position, file_url, is_web, text_links};
use crate::markdown::{LeafKind, MarkdownDocument, PathLinks};
use pled_harness_types::{FILE_LINK_PREFIX, MAX_STAT_PATHS};

type HandedFile = (String, Option<u32>);

/// What one answer names.
#[derive(Default)]
pub(super) struct CellLinks {
    /// The answer's version the scan is of.
    version: u64,
    /// `PathStats` generation the links and cards were built from.
    pub(super) generation: Option<u64>,
    /// Paths named (as written): at most `MAX_STAT_PATHS`, plus the handed-over ones.
    paths: Vec<String>,
    /// `pled://` paths, in order: the files handed over.
    handed: Vec<HandedFile>,
    /// The files handed over that exist, drawn as cards.
    pub(super) cards: Vec<FileCard>,
    /// Web links of the answer, at most `MAX_WEB_LINKS`.
    pub(super) web: Vec<String>,
}

impl CellLinks {
    /// Whether the strip under the answer has anything to show.
    pub(super) fn has_strip(&self) -> bool {
        !self.cards.is_empty() || !self.web.is_empty()
    }
}

/// The paths, handed-over files and web links of `doc`'s prose (code blocks are not looked at).
fn scan(doc: &MarkdownDocument) -> (Vec<String>, Vec<HandedFile>, Vec<String>) {
    let mut paths: Vec<String> = Vec::new();
    let mut handed: Vec<HandedFile> = Vec::new();
    let mut web: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut add_path = |path: String, line: Option<u32>, pled: bool, paths: &mut Vec<String>| {
        if pled && handed.len() < MAX_CARDS && !handed.iter().any(|(known, _)| known == &path) {
            handed.push((path.clone(), line));
        }
        // Handed-over files are always asked about: their cards depend on it.
        if (pled || paths.len() < MAX_STAT_PATHS) && seen.insert(path.clone()) {
            paths.push(path);
        }
    };
    for leaf in doc.leaves() {
        if matches!(leaf.kind, LeafKind::Code { .. }) {
            continue;
        }
        for link in &leaf.links {
            if is_web(&link.url) {
                if web.len() < MAX_WEB_LINKS && !web.iter().any(|known| known == &*link.url) {
                    web.push(link.url.to_string());
                }
            } else if let Some((path, line)) = file_position(&link.url) {
                let pled = link.url.starts_with(FILE_LINK_PREFIX);
                add_path(path, line, pled, &mut paths);
            }
        }
        for link in text_links(&leaf.plain_text, &leaf.code_ranges) {
            match link.target {
                LinkTarget::File { path, pled, line } => add_path(path, line, pled, &mut paths),
                LinkTarget::Web(url) => {
                    if web.len() < MAX_WEB_LINKS && !web.contains(&url) {
                        web.push(url);
                    }
                }
            }
        }
    }
    (paths, handed, web)
}

impl TranscriptView {
    /// Scans finished answers whose text changed, asks the daemon about their paths, and hands
    /// each answer the links and cards of the latest answers. Returns the answers whose strip
    /// changed (their rows change height).
    pub(super) fn sync_file_links(
        &mut self,
        app: &mut AppModel,
        streaming: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Vec<u64> {
        let generation = app.path_stats.generation();
        let mut live = HashSet::new();
        let mut resized = Vec::new();
        for entry in &self.entries {
            let TimelineEntryKind::Assistant { cell_id, .. } = &entry.kind else {
                continue;
            };
            let cell_id = *cell_id;
            live.insert(cell_id);
            if streaming == Some(cell_id) {
                continue;
            }
            let Some(view) = self.markdown_views.get(&cell_id) else {
                continue;
            };
            let links = self.file_links.entry(cell_id).or_default();
            let mut changed = false;
            if links.generation.is_none() || links.version != entry.version {
                changed = true;
                let (paths, handed, web) = scan(view.entity.read(cx).document());
                app.resolve_paths(paths.iter().map(String::as_str));
                *links = CellLinks {
                    version: entry.version,
                    generation: None,
                    paths,
                    handed,
                    cards: Vec::new(),
                    web,
                };
            }
            if links.generation == Some(generation) {
                continue;
            }
            links.generation = Some(generation);
            let resolved: PathLinks = links
                .paths
                .iter()
                .filter_map(|path| {
                    let stat = app.path_stats.get(path)?;
                    Some((path.clone(), SharedString::from(file_url(&stat.path))))
                })
                .collect();
            let cards: Vec<FileCard> = links
                .handed
                .iter()
                .filter_map(|(path, line)| {
                    app.path_stats
                        .get(path)
                        .map(|stat| FileCard::from_stat(stat, *line))
                })
                .collect();
            if cards != links.cards {
                links.cards = cards;
                changed = true;
            }
            if changed {
                resized.push(cell_id);
            }
            view.entity.update(cx, |view, cx| {
                view.set_path_links(Some(Rc::new(resolved)), cx);
            });
        }
        self.file_links.retain(|id, _| live.contains(id));
        resized
    }
}
