//! Memory management view for Settings (`memory.db` notes across Project and Global scopes).
//! Defaults new memories to `config.memory.default_scope`, supports search, scope/kind filters,
//! inline editing, pin toggles, and two-step delete confirmation. Zero idle timers.

use std::collections::BTreeSet;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Render,
    Window, div, px,
};
use pled_harness_i18n::{key, t};
use pled_harness_types::{MemoryDefaultScope, MemoryEntryWire, MemoryKindWire, MemoryScopeWire};

use crate::icons::{pencil_icon, pin_icon, plus_icon, refresh_icon, search_icon, trash_icon};
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{
    Button, Chip, ChipTone, ErrorText, SegmentedControl, SegmentedOption, Switch,
};

use super::settings_remote_logic::ago;
use super::settings_sections::section_heading;

/// Key context pushed on the root of [`MemorySettingsView`].
pub const MEMORY_VIEW_KEY_CONTEXT: &str = "MemorySettingsView";
/// Maximum entries rendered at once so large memory stores stay responsive.
pub const MAX_DISPLAYED_MEMORIES: usize = 200;

/// Filter across memory scopes in the toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryScopeFilter {
    #[default]
    All,
    Project,
    Global,
}

impl MemoryScopeFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Project, Self::Global];

    pub fn label(self) -> String {
        match self {
            Self::All => t!("settings-memory-filter-all"),
            Self::Project => t!("settings-memory-scope-project"),
            Self::Global => t!("settings-memory-scope-global"),
        }
    }

    pub fn as_wire(self) -> Option<MemoryScopeWire> {
        match self {
            Self::All => None,
            Self::Project => Some(MemoryScopeWire::Project),
            Self::Global => Some(MemoryScopeWire::Global),
        }
    }
}

/// Ordered list of all memory kinds for filter chips and the draft selector.
pub const MEMORY_KINDS: [MemoryKindWire; 5] = [
    MemoryKindWire::Fact,
    MemoryKindWire::Preference,
    MemoryKindWire::Decision,
    MemoryKindWire::Lesson,
    MemoryKindWire::Gotcha,
];

/// Events emitted by [`MemorySettingsView`] for the host to dispatch to the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemorySettingsEvent {
    Refresh {
        query: Option<String>,
        scope: Option<MemoryScopeWire>,
    },
    SaveMemory {
        id: Option<String>,
        scope: MemoryScopeWire,
        kind: MemoryKindWire,
        title: String,
        text: String,
        tags: Vec<String>,
        pinned: bool,
    },
    DeleteMemory {
        id: String,
        scope: MemoryScopeWire,
    },
    SetMemoryPinned {
        id: String,
        scope: MemoryScopeWire,
        pinned: bool,
    },
}

struct MemoryDraft {
    editing_id: Option<String>,
    scope: MemoryScopeWire,
    kind: MemoryKindWire,
    pinned: bool,
    title_input: Entity<InlineInput>,
    text_input: Entity<InlineInput>,
    tags_input: Entity<InlineInput>,
    error: Option<String>,
}

/// Self-contained memory management view ready to embed inside Settings.
pub struct MemorySettingsView {
    entries: Vec<MemoryEntryWire>,
    default_scope: MemoryDefaultScope,
    scope_filter: MemoryScopeFilter,
    kind_filter: Option<MemoryKindWire>,
    query: String,
    search_input: Entity<InlineInput>,
    loading: bool,
    error: Option<String>,
    draft: Option<MemoryDraft>,
    armed_delete: Option<(MemoryScopeWire, String)>,
    focus_handle: FocusHandle,
}

impl EventEmitter<MemorySettingsEvent> for MemorySettingsView {}

impl Focusable for MemorySettingsView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MemorySettingsView {
    /// Creates a [`MemorySettingsView`] whose new-memory form defaults to `default_scope`
    /// (`config.memory.default_scope`).
    pub fn new(default_scope: MemoryDefaultScope, _w: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let search_input = cx.new(|cx| {
            InlineInput::localized(key!("settings-memory-search-placeholder"), cx)
                .on_change(move |text, _, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            this.query = text.to_owned();
                            cx.notify();
                        });
                    }
                })
                .on_submit(move |_, _, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.emit_refresh(cx));
                    }
                })
        });
        Self {
            entries: Vec::new(),
            default_scope,
            scope_filter: MemoryScopeFilter::All,
            kind_filter: None,
            query: String::new(),
            search_input,
            loading: false,
            error: None,
            draft: None,
            armed_delete: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn set_default_scope(&mut self, scope: MemoryDefaultScope, cx: &mut Context<Self>) {
        self.default_scope = scope;
        cx.notify();
    }

    pub fn set_entries(&mut self, mut entries: Vec<MemoryEntryWire>, cx: &mut Context<Self>) {
        sort_entries(&mut entries);
        self.entries = entries;
        self.loading = false;
        self.error = None;
        if let Some((scope, id)) = &self.armed_delete
            && !self
                .entries
                .iter()
                .any(|e| e.scope == *scope && e.id == *id)
        {
            self.armed_delete = None;
        }
        cx.notify();
    }

    pub fn apply_saved_entry(&mut self, entry: MemoryEntryWire, cx: &mut Context<Self>) {
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.scope == entry.scope && e.id == entry.id)
        {
            *existing = entry.clone();
        } else {
            self.entries.push(entry.clone());
        }
        sort_entries(&mut self.entries);
        if let Some(draft) = &self.draft
            && (draft.editing_id.is_none()
                || draft.editing_id.as_deref() == Some(entry.id.as_str()))
        {
            self.draft = None;
        }
        self.loading = false;
        self.error = None;
        cx.notify();
    }

    pub fn remove_entry(&mut self, scope: MemoryScopeWire, id: &str, cx: &mut Context<Self>) {
        self.entries.retain(|e| !(e.scope == scope && e.id == id));
        if self.armed_delete.as_ref() == Some(&(scope, id.to_owned())) {
            self.armed_delete = None;
        }
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.editing_id.as_deref() == Some(id))
        {
            self.draft = None;
        }
        cx.notify();
    }

    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }

    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.loading = false;
        self.error = error;
        cx.notify();
    }

    pub fn default_scope(&self) -> MemoryDefaultScope {
        self.default_scope
    }

    pub fn entries(&self) -> &[MemoryEntryWire] {
        &self.entries
    }

    /// Emits [`MemorySettingsEvent::Refresh`] using the active search and scope filters.
    pub fn emit_refresh(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let query = (!self.query.trim().is_empty()).then(|| self.query.trim().to_owned());
        cx.emit(MemorySettingsEvent::Refresh {
            query,
            scope: self.scope_filter.as_wire(),
        });
        cx.notify();
    }

    /// Opens the create form defaulting `scope` to `config.memory.default_scope`.
    pub fn open_create_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = wire_scope_for_default(self.default_scope);
        self.draft = Some(self.build_draft(
            None,
            scope,
            MemoryKindWire::Fact,
            false,
            "",
            "",
            "",
            window,
            cx,
        ));
        self.armed_delete = None;
        cx.notify();
    }

    /// Opens the inline edit form for `entry`.
    pub fn open_edit_form(
        &mut self,
        entry: &MemoryEntryWire,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tags = entry.tags.join(", ");
        self.draft = Some(self.build_draft(
            Some(entry.id.clone()),
            entry.scope,
            entry.kind,
            entry.pinned,
            &entry.title,
            &entry.text,
            &tags,
            window,
            cx,
        ));
        self.armed_delete = None;
        cx.notify();
    }

    pub fn close_form(&mut self, cx: &mut Context<Self>) {
        if self.draft.take().is_some() {
            cx.notify();
        }
    }

    /// Validates the active draft and emits [`MemorySettingsEvent::SaveMemory`].
    pub fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let title = draft.title_input.read(cx).text().trim().to_owned();
        let text = draft.text_input.read(cx).text().trim().to_owned();
        let tags = parse_tags_csv(draft.tags_input.read(cx).text());
        if title.is_empty() && text.is_empty() {
            draft.error = Some(t!("settings-memory-error-empty"));
            cx.notify();
            return;
        }
        let event = MemorySettingsEvent::SaveMemory {
            id: draft.editing_id.clone(),
            scope: draft.scope,
            kind: draft.kind,
            title,
            text,
            tags,
            pinned: draft.pinned,
        };
        draft.error = None;
        cx.emit(event);
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn build_draft(
        &self,
        editing_id: Option<String>,
        scope: MemoryScopeWire,
        kind: MemoryKindWire,
        pinned: bool,
        title: &str,
        text: &str,
        tags: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MemoryDraft {
        let title_input =
            self.make_draft_input(key!("settings-memory-title-placeholder"), title, window, cx);
        let text_input =
            self.make_draft_input(key!("settings-memory-text-placeholder"), text, window, cx);
        let tags_input =
            self.make_draft_input(key!("settings-memory-tags-placeholder"), tags, window, cx);
        title_input.focus_handle(cx).focus(window, cx);
        MemoryDraft {
            editing_id,
            scope,
            kind,
            pinned,
            title_input,
            text_input,
            tags_input,
            error: None,
        }
    }

    fn make_draft_input(
        &self,
        placeholder: &'static str,
        initial: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let entity = cx.new(|cx| {
            InlineInput::localized(placeholder, cx)
                .on_change(move |_, _, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            if let Some(d) = &mut this.draft
                                && d.error.take().is_some()
                            {
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit(move |_, _, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.submit_form(cx));
                    }
                })
                .on_cancel(move |_, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| this.close_form(cx));
                    }
                })
        });
        if !initial.is_empty() {
            entity.update(cx, |input, cx| input.set_text(initial, window, cx));
        }
        entity
    }

    fn press_delete(&mut self, scope: MemoryScopeWire, id: String, cx: &mut Context<Self>) {
        if self.armed_delete.as_ref() == Some(&(scope, id.clone())) {
            self.armed_delete = None;
            cx.emit(MemorySettingsEvent::DeleteMemory { id, scope });
        } else {
            self.armed_delete = Some((scope, id));
        }
        cx.notify();
    }

    fn render_draft_form(
        &self,
        draft: &MemoryDraft,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_edit = draft.editing_id.is_some();
        let scope_opts = vec![
            SegmentedOption::new(
                MemoryScopeWire::Project,
                t!("settings-memory-scope-project"),
            ),
            SegmentedOption::new(MemoryScopeWire::Global, t!("settings-memory-scope-global")),
        ];
        let kind_opts: Vec<SegmentedOption<MemoryKindWire>> = MEMORY_KINDS
            .into_iter()
            .map(|k| SegmentedOption::new(k, memory_kind_label(k)))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .p(theme.spacing.s12)
            .rounded(theme.radii.md)
            .border(theme.borders.thin)
            .border_color(theme.accent_line)
            .bg(theme.surface_2)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(
                        SegmentedControl::new(
                            "settings-memory-draft-scope",
                            scope_opts,
                            draft.scope,
                        )
                        .disabled(is_edit)
                        .on_change(cx.listener(|this, next, _, cx| {
                            if let Some(d) = &mut this.draft {
                                d.scope = *next;
                                cx.notify();
                            }
                        })),
                    )
                    .child({
                        let weak_pin = cx.weak_entity();
                        Switch::new("settings-memory-draft-pin", draft.pinned)
                            .label(t!("settings-memory-label-pinned"))
                            .on_change(move |next, _, cx| {
                                if let Some(view) = weak_pin.upgrade() {
                                    view.update(cx, |this, cx| {
                                        if let Some(d) = &mut this.draft {
                                            d.pinned = next;
                                            cx.notify();
                                        }
                                    });
                                }
                            })
                    }),
            )
            .child(
                SegmentedControl::new("settings-memory-draft-kind", kind_opts, draft.kind)
                    .on_change(cx.listener(|this, next, _, cx| {
                        if let Some(d) = &mut this.draft {
                            d.kind = *next;
                            cx.notify();
                        }
                    })),
            )
            .child(draft.title_input.clone())
            .child(draft.text_input.clone())
            .child(draft.tags_input.clone())
            .when_some(draft.error.clone(), |d, err| {
                d.child(
                    ErrorText::new("settings-memory-draft-err", &err)
                        .color(theme.red)
                        .text_size(theme.font_sizes.fs_11),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(
                        Button::new("settings-memory-save", t!("settings-remote-button-save"))
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.submit_form(cx))),
                    )
                    .child(
                        Button::new(
                            "settings-memory-cancel",
                            t!("settings-remote-button-cancel"),
                        )
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.close_form(cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_entry_card(
        &self,
        ix: usize,
        entry: &MemoryEntryWire,
        now_unix: i64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edit_entry = entry.clone();
        let (pin_id, pin_scope, next_pinned) = (entry.id.clone(), entry.scope, !entry.pinned);
        let (del_id, del_scope) = (entry.id.clone(), entry.scope);
        let armed = self.armed_delete.as_ref() == Some(&(entry.scope, entry.id.clone()));
        let updated = ago((entry.updated_ms / 1_000).max(0), now_unix);
        let scope_tone = if entry.scope == MemoryScopeWire::Global {
            ChipTone::Strong
        } else {
            ChipTone::Neutral
        };
        let title = if entry.title.is_empty() {
            t!("settings-memory-untitled")
        } else {
            entry.title.clone()
        };
        let pin_label = if entry.pinned {
            t!("settings-memory-button-unpin")
        } else {
            t!("settings-memory-button-pin")
        };
        let del_label = if armed {
            t!("settings-memory-button-delete-confirm")
        } else {
            t!("settings-dynamic-rule-remove")
        };
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .px(theme.spacing.s12)
            .py(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(if entry.pinned {
                theme.accent_line
            } else {
                theme.line
            })
            .bg(theme.surface)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .child(Chip::new(memory_scope_label(entry.scope)).tone(scope_tone))
                    .child(
                        Chip::new(memory_kind_label(entry.kind)).tone(memory_kind_tone(entry.kind)),
                    )
                    .when(entry.pinned, |r| {
                        r.child(
                            Chip::new(t!("settings-memory-label-pinned"))
                                .tone(ChipTone::Accent)
                                .leading(pin_icon(theme.accent_text, px(10.0))),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(120.0))
                            .text_size(theme.font_sizes.fs_13)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        Button::new(("settings-memory-pin", ix), pin_label)
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(MemorySettingsEvent::SetMemoryPinned {
                                    id: pin_id.clone(),
                                    scope: pin_scope,
                                    pinned: next_pinned,
                                });
                            })),
                    )
                    .child(
                        Button::new(
                            ("settings-memory-edit", ix),
                            t!("settings-sections-button-edit"),
                        )
                        .ghost()
                        .small()
                        .leading_icon(pencil_icon(theme.fg_dim, px(11.0)))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_edit_form(&edit_entry, window, cx);
                            },
                        )),
                    )
                    .child(
                        Button::new(("settings-memory-delete", ix), del_label)
                            .small()
                            .when(armed, Button::danger)
                            .when(!armed, Button::ghost)
                            .leading_icon(trash_icon(
                                if armed { theme.red } else { theme.fg_dim },
                                px(11.0),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.press_delete(del_scope, del_id.clone(), cx);
                            })),
                    ),
            )
            .when(!entry.text.is_empty(), |c| {
                c.child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(entry.text.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .children(
                        entry
                            .tags
                            .iter()
                            .map(|tag| Chip::new(tag.clone()).mono(true)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(t!(
                                "settings-memory-meta",
                                recalls = entry.recall_count,
                                updated = updated
                            )),
                    ),
            )
            .into_any_element()
    }
}

impl Render for MemorySettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let id = cx.entity_id();
        let now_unix = chrono::Utc::now().timestamp();
        let filtered = filter_memories(
            &self.entries,
            &self.query,
            self.scope_filter,
            self.kind_filter,
        );
        let scope_opts: Vec<SegmentedOption<MemoryScopeFilter>> = MemoryScopeFilter::ALL
            .into_iter()
            .map(|s| SegmentedOption::new(s, s.label()))
            .collect();
        let editing_id = self.draft.as_ref().and_then(|d| d.editing_id.clone());
        let create_form = self
            .draft
            .as_ref()
            .filter(|d| d.editing_id.is_none())
            .map(|d| self.render_draft_form(d, &theme, cx));
        let rows: Vec<AnyElement> = filtered
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                if editing_id.as_deref() == Some(entry.id.as_str())
                    && let Some(draft) = &self.draft
                {
                    self.render_draft_form(draft, &theme, cx)
                } else {
                    self.render_entry_card(ix, entry, now_unix, &theme, cx)
                }
            })
            .collect();
        div()
            .id(("settings-memory-view", id))
            .key_context(MEMORY_VIEW_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s8)
                    .child(section_heading(&t!("settings-memory-heading"), &theme))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(
                                Button::new(
                                    ("settings-memory-refresh", id),
                                    t!("settings-disk-button-refresh"),
                                )
                                .ghost()
                                .small()
                                .leading_icon(refresh_icon(theme.fg_dim, px(12.0)))
                                .on_click(cx.listener(|this, _, _, cx| this.emit_refresh(cx))),
                            )
                            .child(
                                Button::new(
                                    ("settings-memory-new", id),
                                    t!("settings-memory-button-new"),
                                )
                                .primary()
                                .small()
                                .leading_icon(plus_icon(theme.on_accent, px(12.0)))
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.open_create_form(window, cx),
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-memory-hint")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s6)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(theme.spacing.s6)
                                    .flex_1()
                                    .min_w(px(180.0))
                                    .child(search_icon(theme.fg_faint, px(13.0)))
                                    .child(
                                        div().flex_1().min_w_0().child(self.search_input.clone()),
                                    ),
                            )
                            .child(
                                SegmentedControl::new(
                                    ("settings-memory-scope-filter", id),
                                    scope_opts,
                                    self.scope_filter,
                                )
                                .on_change(cx.listener(
                                    |this, next, _, cx| {
                                        this.scope_filter = *next;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(theme.spacing.s4)
                            .child(
                                Button::new(
                                    "settings-memory-kind-all",
                                    t!("settings-memory-filter-all"),
                                )
                                .ghost()
                                .small()
                                .active(self.kind_filter.is_none())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.kind_filter = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .children(MEMORY_KINDS.into_iter().enumerate().map(|(ix, kind)| {
                                let active = self.kind_filter == Some(kind);
                                Button::new(("settings-memory-kind", ix), memory_kind_label(kind))
                                    .ghost()
                                    .small()
                                    .active(active)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.kind_filter = if active { None } else { Some(kind) };
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(
                    ErrorText::new("settings-memory-error", &err)
                        .color(theme.red)
                        .text_size(theme.font_sizes.fs_12),
                )
            })
            .children(create_form)
            .when(rows.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(if self.loading {
                            t!("settings-memory-loading")
                        } else {
                            t!("settings-memory-empty")
                        }),
                )
            })
            .when(!rows.is_empty(), |this| {
                this.child(div().flex().flex_col().gap(theme.spacing.s4).children(rows))
            })
    }
}

/// Converts `config.memory.default_scope` into the wire scope for new memories.
pub const fn wire_scope_for_default(default_scope: MemoryDefaultScope) -> MemoryScopeWire {
    match default_scope {
        MemoryDefaultScope::Project => MemoryScopeWire::Project,
        MemoryDefaultScope::Global => MemoryScopeWire::Global,
    }
}

/// Parses comma-separated tags, trimming whitespace and deduplicating while keeping order.
pub fn parse_tags_csv(raw: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for part in raw.split(',') {
        let tag = part.trim();
        if !tag.is_empty() && seen.insert(tag.to_ascii_lowercase()) {
            out.push(tag.to_owned());
        }
    }
    out
}

/// Filters and orders memories (pinned first, newest `updated_ms` first), capped to [`MAX_DISPLAYED_MEMORIES`].
pub fn filter_memories<'a>(
    entries: &'a [MemoryEntryWire],
    query: &str,
    scope: MemoryScopeFilter,
    kind: Option<MemoryKindWire>,
) -> Vec<&'a MemoryEntryWire> {
    let needle = query.trim().to_lowercase();
    let mut out: Vec<&'a MemoryEntryWire> = entries
        .iter()
        .filter(|e| scope.as_wire().is_none_or(|s| e.scope == s))
        .filter(|e| kind.is_none_or(|k| e.kind == k))
        .filter(|e| {
            needle.is_empty()
                || e.title.to_lowercase().contains(&needle)
                || e.text.to_lowercase().contains(&needle)
                || e.tags.iter().any(|t| t.to_lowercase().contains(&needle))
        })
        .collect();
    out.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_ms.cmp(&a.updated_ms))
            .then_with(|| a.title.cmp(&b.title))
    });
    out.truncate(MAX_DISPLAYED_MEMORIES);
    out
}

pub fn memory_scope_label(scope: MemoryScopeWire) -> String {
    match scope {
        MemoryScopeWire::Project => t!("settings-memory-scope-project"),
        MemoryScopeWire::Global => t!("settings-memory-scope-global"),
    }
}

pub fn memory_kind_label(kind: MemoryKindWire) -> String {
    match kind {
        MemoryKindWire::Fact => t!("settings-memory-kind-fact"),
        MemoryKindWire::Preference => t!("settings-memory-kind-preference"),
        MemoryKindWire::Decision => t!("settings-memory-kind-decision"),
        MemoryKindWire::Lesson => t!("settings-memory-kind-lesson"),
        MemoryKindWire::Gotcha => t!("settings-memory-kind-gotcha"),
    }
}

pub fn memory_kind_tone(kind: MemoryKindWire) -> ChipTone {
    match kind {
        MemoryKindWire::Fact => ChipTone::Neutral,
        MemoryKindWire::Preference => ChipTone::Cyan,
        MemoryKindWire::Decision => ChipTone::Accent,
        MemoryKindWire::Lesson => ChipTone::Green,
        MemoryKindWire::Gotcha => ChipTone::Yellow,
    }
}

fn sort_entries(entries: &mut [MemoryEntryWire]) {
    entries.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_ms.cmp(&a.updated_ms))
            .then_with(|| a.title.cmp(&b.title))
    });
}
