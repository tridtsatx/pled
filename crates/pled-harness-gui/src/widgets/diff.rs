//! Unified and side-by-side GPUI diff viewer with syntax highlighting, intra-line word marks,
//! collapsible unchanged context expanders, and per-column horizontal scrolling.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, IntoElement, Pixels, RenderOnce, ScrollHandle, SharedString,
    Window, div, px,
};
use pled_harness_i18n::t;
use pled_harness_render::syntax::{Lang, detect_lang};

use crate::theme::ActiveTheme as _;

use super::code_block::FindHighlight;
use super::diff_model::{DiffDocument, DiffHunk};
use super::diff_render::{SplitViewScroll, render_split_view, render_unified_view};
use super::path_label::path_label;
use super::scrollbar::Scrollbar;
use super::segmented::{SegmentedControl, SegmentedOption};

type ModeChangeHandler = Rc<dyn Fn(DiffMode, &mut Window, &mut App)>;

/// Presentation layout for [`Diff`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffMode {
    #[default]
    Unified,
    Split,
}

enum DiffSource {
    Texts { old: String, new: String },
    Hunks(Vec<DiffHunk>),
    UnifiedPatch(String),
    Ready(Arc<DiffDocument>),
}

pub(crate) struct DiffViewState {
    cached_key: Option<u64>,
    cached_doc: Arc<DiffDocument>,
    mode: DiffMode,
    pub(crate) expanded_ids: HashSet<usize>,
    unified_x_scroll: ScrollHandle,
    left_x_scroll: ScrollHandle,
    right_x_scroll: ScrollHandle,
    y_scroll: ScrollHandle,
}

/// Interactive unified or split diff viewer backed by [`DiffDocument`].
#[derive(IntoElement)]
pub struct Diff {
    id: ElementId,
    source: DiffSource,
    mode: Option<DiffMode>,
    default_mode: DiffMode,
    lang: Option<Lang>,
    lang_hint: Option<SharedString>,
    title: Option<SharedString>,
    show_header: bool,
    context_radius: usize,
    max_height: Option<Pixels>,
    find_highlight: Option<FindHighlight>,
    on_mode_change: Option<ModeChangeHandler>,
}

impl Diff {
    /// Creates a diff viewer comparing `old` and `new` file contents.
    pub fn from_texts(
        id: impl Into<ElementId>,
        old: impl Into<String>,
        new: impl Into<String>,
    ) -> Self {
        Self::new_with_source(
            id,
            DiffSource::Texts {
                old: old.into(),
                new: new.into(),
            },
        )
    }

    /// Creates a diff viewer from pre-computed hunks.
    pub fn from_hunks(id: impl Into<ElementId>, hunks: Vec<DiffHunk>) -> Self {
        Self::new_with_source(id, DiffSource::Hunks(hunks))
    }

    /// Creates a diff viewer by parsing standard unified diff patch text.
    pub fn from_unified(id: impl Into<ElementId>, patch: impl Into<String>) -> Self {
        Self::new_with_source(id, DiffSource::UnifiedPatch(patch.into()))
    }

    /// Creates a diff viewer directly from an already-built [`DiffDocument`].
    pub fn from_document(id: impl Into<ElementId>, document: DiffDocument) -> Self {
        Self::new_with_source(id, DiffSource::Ready(Arc::new(document)))
    }

    fn new_with_source(id: impl Into<ElementId>, source: DiffSource) -> Self {
        Self {
            id: id.into(),
            source,
            mode: None,
            default_mode: DiffMode::Unified,
            lang: None,
            lang_hint: None,
            title: None,
            show_header: true,
            context_radius: 3,
            max_height: None,
            find_highlight: None,
            on_mode_change: None,
        }
    }

    /// Highlights case-insensitive find matches across diff rows (zero overhead when `None`).
    pub fn find_highlight(mut self, highlight: Option<FindHighlight>) -> Self {
        self.find_highlight = highlight.filter(|h| !h.query.is_empty());
        self
    }

    /// Controls whether the diff renders in `Unified` or `Split` mode externally.
    pub fn mode(mut self, mode: DiffMode) -> Self {
        self.mode = Some(mode);
        self
    }

    /// Sets the initial mode when uncontrolled.
    pub fn default_mode(mut self, mode: DiffMode) -> Self {
        self.default_mode = mode;
        self
    }

    /// Overrides syntax language detection explicitly.
    pub fn lang(mut self, lang: Lang) -> Self {
        self.lang = Some(lang);
        self
    }

    /// Supplies a filename or language tag for syntax detection.
    pub fn lang_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.lang_hint = Some(hint.into());
        self
    }

    /// Sets both header path label and syntax detection hint when unset.
    pub fn file_path(mut self, path: impl Into<SharedString>) -> Self {
        let shared = path.into();
        if self.lang_hint.is_none() {
            self.lang_hint = Some(shared.clone());
        }
        self.title = Some(shared);
        self
    }

    /// Sets the header title displayed above the diff.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Shows or hides the header bar with stats and Unified/Split switcher.
    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    /// Configures how many unchanged context lines stay visible around changes (defaults to 3).
    pub fn context_radius(mut self, radius: usize) -> Self {
        self.context_radius = radius;
        self
    }

    /// Bounds the vertical viewport height and attaches a vertical scrollbar.
    pub fn max_height(mut self, max_height: Pixels) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// Notifies when the user toggles Unified/Split in the built-in header.
    pub fn on_mode_change(
        mut self,
        handler: impl Fn(DiffMode, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mode_change = Some(Rc::new(handler));
        self
    }
}

fn source_cache_key(
    source: &DiffSource,
    lang: Option<Lang>,
    hint: Option<&str>,
    context_radius: usize,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    std::mem::discriminant(&lang).hash(&mut hasher);
    if let Some(l) = lang {
        format!("{l:?}").hash(&mut hasher);
    }
    hint.hash(&mut hasher);
    context_radius.hash(&mut hasher);

    match source {
        DiffSource::Texts { old, new } => {
            0_u8.hash(&mut hasher);
            old.hash(&mut hasher);
            new.hash(&mut hasher);
        }
        DiffSource::Hunks(hunks) => {
            1_u8.hash(&mut hasher);
            hunks.len().hash(&mut hasher);
            for hunk in hunks {
                hunk.old_start.hash(&mut hasher);
                hunk.new_start.hash(&mut hasher);
                hunk.lines.len().hash(&mut hasher);
                for line in &hunk.lines {
                    std::mem::discriminant(&line.kind).hash(&mut hasher);
                    line.text.hash(&mut hasher);
                }
            }
        }
        DiffSource::UnifiedPatch(patch) => {
            2_u8.hash(&mut hasher);
            patch.hash(&mut hasher);
        }
        DiffSource::Ready(doc) => {
            3_u8.hash(&mut hasher);
            Arc::as_ptr(doc).hash(&mut hasher);
        }
    }

    hasher.finish()
}

fn build_document(
    source: DiffSource,
    lang: Option<Lang>,
    hint: Option<&str>,
    context_radius: usize,
) -> Arc<DiffDocument> {
    let resolved_lang = lang.or_else(|| hint.and_then(detect_lang));
    match source {
        DiffSource::Texts { old, new } => Arc::new(DiffDocument::from_texts_with_context(
            &old,
            &new,
            resolved_lang,
            hint,
            context_radius,
        )),
        DiffSource::Hunks(hunks) => Arc::new(DiffDocument::from_hunks(hunks, resolved_lang, hint)),
        DiffSource::UnifiedPatch(patch) => {
            Arc::new(DiffDocument::from_unified(&patch, resolved_lang, hint))
        }
        DiffSource::Ready(doc) => doc,
    }
}

impl RenderOnce for Diff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hint_str = self.lang_hint.as_deref();
        let next_key = source_cache_key(&self.source, self.lang, hint_str, self.context_radius);

        let default_mode = self.default_mode;
        let state =
            window.use_keyed_state((self.id.clone(), "diff-state"), cx, |_, _| DiffViewState {
                cached_key: None,
                cached_doc: Arc::new(DiffDocument::default()),
                mode: default_mode,
                expanded_ids: HashSet::new(),
                unified_x_scroll: ScrollHandle::new(),
                left_x_scroll: ScrollHandle::new(),
                right_x_scroll: ScrollHandle::new(),
                y_scroll: ScrollHandle::new(),
            });

        let doc = if let DiffSource::Ready(ready) = self.source {
            if state.read(cx).cached_key != Some(next_key) {
                state.update(cx, |st, _| {
                    st.cached_key = Some(next_key);
                    st.expanded_ids.clear();
                });
            }
            ready
        } else {
            if state.read(cx).cached_key != Some(next_key) {
                let built = build_document(self.source, self.lang, hint_str, self.context_radius);
                state.update(cx, |st, _| {
                    st.cached_key = Some(next_key);
                    st.cached_doc = built;
                    st.expanded_ids.clear();
                });
            }
            state.read(cx).cached_doc.clone()
        };

        let (active_mode, expanded_ids, u_scroll, l_scroll, r_scroll, y_scroll) = {
            let st = state.read(cx);
            (
                self.mode.unwrap_or(st.mode),
                st.expanded_ids.clone(),
                st.unified_x_scroll.clone(),
                st.left_x_scroll.clone(),
                st.right_x_scroll.clone(),
                st.y_scroll.clone(),
            )
        };

        let max_ln = doc.max_line_number.max(1);
        let digits = format!("{max_ln}").len().max(2);
        let ln_col_w = px((digits as f32 * 7.5) + 14.0);

        let narrow_wrap = window.viewport_size().width < px(480.0);
        let find_hl = self.find_highlight.as_ref();
        let diff_content = match active_mode {
            DiffMode::Unified => render_unified_view(
                &self.id,
                &doc,
                &expanded_ids,
                u_scroll,
                state.clone(),
                ln_col_w,
                find_hl,
                narrow_wrap,
                cx,
            ),
            DiffMode::Split => render_split_view(
                &self.id,
                &doc,
                &expanded_ids,
                SplitViewScroll {
                    left: l_scroll,
                    right: r_scroll,
                },
                state.clone(),
                ln_col_w,
                find_hl,
                cx,
            ),
        };

        let theme = cx.theme();
        let mode_controlled = self.mode.is_some();
        let mode_handler = self.on_mode_change;
        let mode_state = state;

        let header = self.show_header.then(|| {
            let title_text = self
                .title
                .clone()
                .or_else(|| self.lang_hint.clone())
                .unwrap_or_else(|| SharedString::from(t!("transcript-diff-title")));

            let switcher = SegmentedControl::new(
                (self.id.clone(), "mode-seg"),
                vec![
                    SegmentedOption::new(DiffMode::Unified, t!("transcript-diff-mode-unified")),
                    SegmentedOption::new(DiffMode::Split, t!("transcript-diff-mode-split")),
                ],
                active_mode,
            )
            .on_change(move |next_mode, window, cx| {
                if !mode_controlled {
                    mode_state.update(cx, |st, cx| {
                        st.mode = *next_mode;
                        cx.notify();
                    });
                }
                if let Some(handler) = &mode_handler {
                    handler(*next_mode, window, cx);
                }
            });

            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x(theme.spacing.s8)
                .gap_y(theme.spacing.s4)
                .min_h(theme.components.diff.header_height)
                .py(theme.spacing.s4)
                .px(theme.spacing.s12)
                .bg(theme.surface)
                .border_b(theme.components.diff.border_width)
                .border_color(theme.components.diff.border_color)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .flex_1()
                        .min_w(px(140.0))
                        .child(
                            // The title is usually a path: it gives way before the
                            // stats and the switcher, keeping the file name.
                            path_label(&title_text, theme.fg_dim, theme.fg_strong)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_shrink_0()
                                .items_center()
                                .gap(theme.spacing.s6)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .child(div().text_color(theme.green).child({
                                    let additions = doc.stats.additions;
                                    format!("+{additions}")
                                }))
                                .child(div().text_color(theme.red).child({
                                    let deletions = doc.stats.deletions;
                                    format!("-{deletions}")
                                })),
                        ),
                )
                .child(div().flex_shrink_0().child(switcher))
        });

        let body: AnyElement = if let Some(max_h) = self.max_height {
            div()
                .relative()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .id((self.id.clone(), "diff-y-scroll"))
                        .w_full()
                        .min_w_0()
                        .max_h(max_h)
                        .overflow_y_scroll()
                        .track_scroll(&y_scroll)
                        .on_scroll(super::scrollbar::contain_scroll(y_scroll.clone()))
                        .child(diff_content),
                )
                .child(Scrollbar::vertical(
                    (self.id.clone(), "diff-v-bar"),
                    y_scroll,
                ))
                .into_any_element()
        } else {
            diff_content
        };

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .rounded(theme.components.diff.radius)
            .border(theme.components.diff.border_width)
            .border_color(theme.components.diff.border_color)
            .bg(theme.components.diff.bg)
            .overflow_hidden()
            .children(header)
            .child(body)
    }
}
