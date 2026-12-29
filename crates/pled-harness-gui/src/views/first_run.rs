//! Full-screen 3-step onboarding view (`FirstRunView`) matching the mockup's first-run screen.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, Render,
    ScrollHandle, Window, div, px,
};
use pled_harness_i18n::t;

use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ErrorText, KbdGroup, Scrollbar};

pub use super::first_run_input::{
    FirstRunFolderOption, FirstRunImportSource, FirstRunInput, FirstRunProviderOption,
    FirstRunSelectedProvider, compact_home_path, is_first_run_ready,
};
use super::first_run_provider_auth::FirstRunProviderAuth;
use super::first_run_provider_step::render_provider_step;
use super::first_run_steps::{activate_focused_tab_stop, render_folder_step, render_import_step};
use super::first_run_telemetry::render_telemetry_step;
use super::provider_auth_logic::{CustomProviderDraft, SecretKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FirstRunFocusId {
    ProviderChange,
    ProviderOption(usize),
    MoreProviders,
    MoreProviderOption(usize),
    ProviderAdd,
    ApiKeySave,
    ApiKeyCancel,
    CustomSave,
    CustomCancel,
    FolderChange,
    FolderOption(usize),
    BrowseFolder,
    OpenImport,
    ReviewImport(usize),
    StartSession,
    BeginnerMode,
    ImportSetup,
    OpenPalette,
    OpenShortcuts,
}

pub(super) fn focus_stop_wrap(
    focus_id: FirstRunFocusId,
    view: &mut FirstRunView,
    radii: gpui::Pixels,
    theme: &crate::theme::Theme,
    cx: &mut Context<FirstRunView>,
    child: gpui::AnyElement,
) -> gpui::AnyElement {
    let handle = view.focus_stop(focus_id, cx);
    div()
        .track_focus(&handle)
        .tab_index(0)
        .rounded(radii)
        .focus_visible(|s| s.shadow(vec![theme.focus_ring_shadow()]))
        .child(child)
        .into_any_element()
}

/// Key context pushed on the root of [`FirstRunView`].
pub const FIRST_RUN_KEY_CONTEXT: &str = "FirstRunView";

/// Events emitted by [`FirstRunView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstRunEvent {
    ConnectProvider(String),
    SaveApiKey {
        provider: String,
        key: SecretKey,
    },
    SaveCustomProvider {
        draft: CustomProviderDraft,
        is_new: bool,
    },
    ConnectCustomEndpoint,
    UseFreeModels,
    CheckProviderAuth,
    ChangeProvider,
    SelectFolder(PathBuf),
    BrowseFolder,
    ChangeFolder,
    ReviewImport(String),
    OpenImport,
    StartSession {
        provider_id: String,
        folder: PathBuf,
    },
    /// Onboarding finished without a provider (the step is optional): no session can start without a
    /// model, so the host leaves the screen and shows the no-provider state in `folder`.
    StartWithoutProvider {
        folder: PathBuf,
    },
    OpenPalette,
    OpenShortcuts,
    /// The optional telemetry switch was flipped; never blocks finishing onboarding.
    SetTelemetry(bool),
    /// The "count this install as active" switch was flipped; never blocks onboarding.
    SetHeartbeat(bool),
    /// The Beginner Mode choice was flipped on first run.
    SetBeginnerMode(bool),
    /// User clicked "Import setup file…" to apply a `.toml` setup bundle without a terminal.
    ImportSetupFile,
}

/// Full-screen 3-step first-run onboarding view.
pub struct FirstRunView {
    pub(super) input: FirstRunInput,
    pub(super) provider_auth: FirstRunProviderAuth,
    pub(super) copied_cli_provider: Option<String>,
    /// The provider picker (opened by "Add provider") is showing (view-only state).
    pub(super) provider_picker_open: bool,
    /// "More providers" is expanded (view-only state, not part of the input snapshot).
    pub(super) providers_expanded: bool,
    /// "What is sent" under the telemetry switch is open.
    pub(super) telemetry_details_open: bool,
    pub(super) tab_stops: HashMap<FirstRunFocusId, FocusHandle>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<FirstRunEvent> for FirstRunView {}

impl Focusable for FirstRunView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FirstRunView {
    /// Creates a new [`FirstRunView`] from `input`.
    pub fn new(mut input: FirstRunInput, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        if input.provider_options.is_empty() {
            input.provider_options = FirstRunProviderOption::defaults();
        }
        Self {
            input,
            provider_auth: FirstRunProviderAuth::default(),
            copied_cli_provider: None,
            provider_picker_open: false,
            providers_expanded: false,
            telemetry_details_open: false,
            tab_stops: HashMap::new(),
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub(super) fn focus_stop(
        &mut self,
        id: FirstRunFocusId,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        self.tab_stops
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Returns a clone of the current onboarding input snapshot.
    pub fn input(&self) -> &FirstRunInput {
        &self.input
    }

    /// Replaces the onboarding snapshot (e.g. after sign-in or folder pick finishes).
    pub fn set_input(&mut self, mut input: FirstRunInput, cx: &mut Context<Self>) {
        if input.provider_options.is_empty() {
            input.provider_options = FirstRunProviderOption::defaults();
        }
        self.input.update_snapshot(input);
        cx.notify();
    }

    /// Marks Step 1 complete with `provider`.
    pub fn set_selected_provider(
        &mut self,
        provider: Option<FirstRunSelectedProvider>,
        cx: &mut Context<Self>,
    ) {
        self.input.selected_provider = provider;
        cx.notify();
    }

    /// Marks Step 2 complete with `folder`.
    pub fn set_selected_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.input.selected_folder = folder;
        cx.notify();
    }

    /// Returns whether onboarding can finish (a folder is chosen; the provider is optional).
    pub fn is_ready(&self) -> bool {
        is_first_run_ready(&self.input)
    }

    pub(super) fn emit_start(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.input.selected_folder.clone() else {
            return;
        };
        if let Some(provider) = self.input.selected_provider.as_ref() {
            cx.emit(FirstRunEvent::StartSession {
                provider_id: provider.id.clone(),
                folder,
            });
        } else {
            cx.emit(FirstRunEvent::StartWithoutProvider { folder });
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;
        let primary = mods.control || mods.platform;

        if key == "tab" && !primary && !mods.alt {
            if mods.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        if key == "escape" && !mods.modified() && self.provider_auth.state.is_open() {
            self.close_provider_auth_form(window, cx);
            cx.stop_propagation();
            return;
        }
        if !mods.modified()
            && matches!(key, "enter" | "space" | " ")
            && activate_focused_tab_stop(self, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if primary && !mods.alt {
            match key {
                "o" => {
                    cx.emit(FirstRunEvent::BrowseFolder);
                    cx.stop_propagation();
                }
                "k" => {
                    cx.emit(FirstRunEvent::OpenPalette);
                    cx.stop_propagation();
                }
                "/" => {
                    cx.emit(FirstRunEvent::OpenShortcuts);
                    cx.stop_propagation();
                }
                _ => {}
            }
        } else if key == "enter"
            && !mods.modified()
            && self.is_ready()
            && !self.provider_auth.state.is_open()
        {
            self.emit_start(cx);
            cx.stop_propagation();
        }
    }
}

impl Render for FirstRunView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let ready = self.is_ready();

        // No provider is the same as skipping it: the provider step is optional.
        let skipped = self.input.selected_provider.is_none();
        let status_caption = match (ready, skipped) {
            (true, true) => t!("settings-first-run-welcome-status-skipped"),
            (true, false) => t!("settings-first-run-welcome-status-ready"),
            (false, _) => t!("settings-first-run-welcome-status-incomplete"),
        };
        let start_label = if skipped {
            t!("settings-first-run-welcome-start-without-provider-button")
        } else {
            t!("settings-first-run-welcome-start-button")
        };

        let notice_banner = self.input.config_notice.as_ref().map(|notice| {
            div()
                .mb(theme.spacing.s16)
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .bg(theme.yellow_soft)
                .border(theme.borders.thin)
                .border_color(theme.yellow.opacity(0.4))
                .rounded(theme.radii.md)
                .child(
                    ErrorText::new(("fr-config-notice", entity_id), notice)
                        .color(theme.fg)
                        .text_size(theme.font_sizes.fs_12),
                )
        });

        let provider_step = render_provider_step(self, &theme, cx);
        let folder_step = render_folder_step(self, &theme, cx);
        let import_step = render_import_step(self, &theme, cx);
        let telemetry_step = (!self.input.remote).then(|| render_telemetry_step(self, &theme, cx));
        let setup_strip = (!self.input.remote).then(|| render_setup_import_strip(self, &theme, cx));
        let beginner_step = render_beginner_mode_step(self, &theme, cx);
        let start_btn = {
            let btn = Button::new(("fr-start", entity_id), start_label)
                .primary()
                .disabled(!ready)
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.emit_start(cx);
                }))
                .into_any_element();
            if ready {
                focus_stop_wrap(
                    FirstRunFocusId::StartSession,
                    self,
                    theme.radii.md,
                    &theme,
                    cx,
                    btn,
                )
            } else {
                btn
            }
        };
        let palette_handle = self.focus_stop(FirstRunFocusId::OpenPalette, cx);
        let shortcuts_handle = self.focus_stop(FirstRunFocusId::OpenShortcuts, cx);

        let inner = div()
            .w_full()
            .max_w(px(620.0))
            .px(theme.spacing.s24)
            .pt(px(64.0))
            .pb(theme.spacing.s48)
            .flex()
            .flex_col()
            .child(
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_20)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .mb(theme.spacing.s8)
                    .child("Pled Harness"),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_14)
                    .text_color(theme.fg_dim)
                    .mb(theme.spacing.s32)
                    .child(t!("settings-first-run-welcome-tagline")),
            )
            .children(notice_banner)
            .children(setup_strip)
            .child(provider_step)
            .child(folder_step)
            .child(import_step)
            .child(beginner_step)
            .children(telemetry_step)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s12)
                    .mt(theme.spacing.s24)
                    .child(start_btn)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_faint)
                            .child(status_caption),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s16)
                    .mt(theme.spacing.s32)
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(
                        div()
                            .id(("fr-open-palette", entity_id))
                            .track_focus(&palette_handle)
                            .tab_index(0)
                            .rounded(theme.radii.sm)
                            .focus_visible(|s| s.shadow(vec![theme.focus_ring_shadow()]))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .hover(|s| s.text_color(theme.fg_strong))
                            .on_click(cx.listener(|_this, _, _window, cx| {
                                cx.emit(FirstRunEvent::OpenPalette);
                            }))
                            .child(KbdGroup::new(["Ctrl", "K"]))
                            .child(t!("settings-first-run-welcome-commands-label")),
                    )
                    .child(
                        div()
                            .id(("fr-open-shortcuts", entity_id))
                            .track_focus(&shortcuts_handle)
                            .tab_index(0)
                            .rounded(theme.radii.sm)
                            .focus_visible(|s| s.shadow(vec![theme.focus_ring_shadow()]))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .hover(|s| s.text_color(theme.fg_strong))
                            .on_click(cx.listener(|_this, _, _window, cx| {
                                cx.emit(FirstRunEvent::OpenShortcuts);
                            }))
                            .child(KbdGroup::new(["Ctrl", "/"]))
                            .child(t!("settings-first-run-welcome-shortcuts-label")),
                    )
                    .child(
                        div()
                            .text_color(theme.fg_faint)
                            .child(t!("settings-first-run-welcome-palette-hint")),
                    ),
            );

        div()
            .id(("first-run-view", entity_id))
            .key_context(FIRST_RUN_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .id(("first-run-scroll", entity_id))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(div().w_full().flex().flex_col().items_center().child(inner)),
            )
            .child(Scrollbar::vertical(
                ("first-run-scrollbar", entity_id),
                self.scroll_handle.clone(),
            ))
    }
}

fn render_setup_import_strip(
    view: &mut FirstRunView,
    theme: &crate::theme::Theme,
    cx: &mut Context<FirstRunView>,
) -> gpui::AnyElement {
    let entity_id = cx.entity_id();
    let import_btn = focus_stop_wrap(
        FirstRunFocusId::ImportSetup,
        view,
        theme.radii.sm,
        theme,
        cx,
        Button::new(
            ("fr-import-setup", entity_id),
            t!("settings-first-run-setup-import-button"),
        )
        .small()
        .on_click(cx.listener(|_this, _, _window, cx| {
            cx.emit(FirstRunEvent::ImportSetupFile);
        }))
        .into_any_element(),
    );
    div()
        .mb(theme.spacing.s16)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("settings-first-run-setup-hint")),
        )
        .child(import_btn)
        .into_any_element()
}

fn render_beginner_mode_step(
    view: &mut FirstRunView,
    theme: &crate::theme::Theme,
    cx: &mut Context<FirstRunView>,
) -> gpui::AnyElement {
    let selected = view.input.beginner_mode;
    let control = crate::widgets::SegmentedControl::new(
        "fr-beginner-mode-seg",
        vec![
            crate::widgets::SegmentedOption::new(false, t!("settings-first-run-mode-standard")),
            crate::widgets::SegmentedOption::new(true, t!("settings-first-run-mode-beginner")),
        ],
        selected,
    )
    .on_change(cx.listener(|this, next: &bool, _window, cx| {
        this.input.beginner_mode = *next;
        cx.emit(FirstRunEvent::SetBeginnerMode(*next));
        cx.notify();
    }));
    let wrapped = focus_stop_wrap(
        FirstRunFocusId::BeginnerMode,
        view,
        theme.radii.sm,
        theme,
        cx,
        control.into_any_element(),
    );
    div()
        .py(theme.spacing.s12)
        // Align with step rows that reserve a 15px icon + s12 (12px) gap on the left.
        .pl(px(15.0) + theme.spacing.s12)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s12)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(t!("settings-first-run-beginner-title")),
                )
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-first-run-beginner-desc")),
                ),
        )
        .child(wrapped)
        .into_any_element()
}
