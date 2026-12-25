//! Step rows for [`super::FirstRunView`]: provider connection, workspace folder, and import.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div, px};
use pled_harness_i18n::t;

use crate::icons::{arrow_right_icon, check_icon, circle_icon, folder_open_icon, git_branch_icon};
use crate::theme::Theme;
use crate::widgets::{Button, KbdGroup};

use super::first_run::{
    FirstRunEvent, FirstRunFocusId, FirstRunView, compact_home_path, focus_stop_wrap,
};
use super::first_run_provider_step::{activate_first_run_option, activate_more_provider_option};

pub(super) fn activate_focused_tab_stop(
    view: &mut FirstRunView,
    window: &mut Window,
    cx: &mut Context<FirstRunView>,
) -> bool {
    let active = view
        .tab_stops
        .iter()
        .find(|(_, handle)| handle.is_focused(window))
        .map(|(id, _)| *id);
    let Some(id) = active else { return false };
    match id {
        FirstRunFocusId::ProviderChange => view.change_provider(cx),
        FirstRunFocusId::ProviderOption(ix) => activate_first_run_option(view, ix, window, cx),
        FirstRunFocusId::MoreProviderOption(ix) => {
            activate_more_provider_option(view, ix, window, cx);
        }
        FirstRunFocusId::MoreProviders => view.toggle_more_providers(cx),
        FirstRunFocusId::ProviderAdd => view.toggle_provider_picker(cx),
        FirstRunFocusId::ApiKeySave => view.submit_api_key_input(cx),
        FirstRunFocusId::CustomSave => view.submit_custom_provider_form(cx),
        FirstRunFocusId::ApiKeyCancel | FirstRunFocusId::CustomCancel => {
            view.close_provider_auth_form(window, cx);
        }
        FirstRunFocusId::FolderChange => {
            view.input.selected_folder = None;
            cx.emit(FirstRunEvent::ChangeFolder);
            cx.notify();
        }
        FirstRunFocusId::FolderOption(ix) => {
            if let Some(opt) = view.input.folder_options.get(ix) {
                let path = opt.path.clone();
                view.input.selected_folder = Some(path.clone());
                cx.emit(FirstRunEvent::SelectFolder(path));
                cx.notify();
            }
        }
        FirstRunFocusId::BrowseFolder => cx.emit(FirstRunEvent::BrowseFolder),
        FirstRunFocusId::OpenImport => cx.emit(FirstRunEvent::OpenImport),
        FirstRunFocusId::ReviewImport(ix) => {
            if let Some(src) = view.input.import_sources.get(ix) {
                cx.emit(FirstRunEvent::ReviewImport(src.id.clone()));
            }
        }
        FirstRunFocusId::StartSession => view.emit_start(cx),
        FirstRunFocusId::BeginnerMode => {
            let next = !view.input.beginner_mode;
            view.input.beginner_mode = next;
            cx.emit(FirstRunEvent::SetBeginnerMode(next));
            cx.notify();
        }
        FirstRunFocusId::ImportSetup => cx.emit(FirstRunEvent::ImportSetupFile),
        FirstRunFocusId::OpenPalette => cx.emit(FirstRunEvent::OpenPalette),
        FirstRunFocusId::OpenShortcuts => cx.emit(FirstRunEvent::OpenShortcuts),
    }
    true
}

pub(super) fn render_step_row(
    done: bool,
    top_border: bool,
    bottom_border: bool,
    title: AnyElement,
    body: AnyElement,
    theme: &Theme,
) -> AnyElement {
    let mark = if done {
        check_icon(theme.green, px(15.0)).into_any_element()
    } else {
        circle_icon(theme.fg_faint, px(15.0)).into_any_element()
    };

    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s12)
        .py(theme.spacing.s16)
        .when(top_border, |this| {
            this.border_t(theme.borders.thin).border_color(theme.line)
        })
        .when(bottom_border, |this| {
            this.border_b(theme.borders.thin).border_color(theme.line)
        })
        .child(div().pt(theme.spacing.s2).flex_shrink_0().child(mark))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme.spacing.s4)
                .child(title)
                .child(body),
        )
        .into_any_element()
}

pub(super) fn render_folder_step(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> AnyElement {
    let done = view.input.selected_folder.is_some();
    let title = div()
        .text_size(theme.font_sizes.fs_13)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_strong)
        .child(t!("settings-first-run-steps-folder-title"))
        .into_any_element();

    let body = if let Some(folder) = view.input.selected_folder.clone() {
        let change_btn = Button::new(
            "fr-change-folder",
            t!("settings-first-run-steps-folder-change-button"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(|this, _, _window, cx| {
            this.input.selected_folder = None;
            cx.emit(FirstRunEvent::ChangeFolder);
            cx.notify();
        }))
        .into_any_element();
        let change_el = focus_stop_wrap(
            FirstRunFocusId::FolderChange,
            view,
            theme.radii.md,
            theme,
            cx,
            change_btn,
        );
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s12)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .truncate()
                    .child(compact_home_path(&folder)),
            )
            .child(div().flex_shrink_0().child(change_el))
            .into_any_element()
    } else {
        let options = view.input.folder_options.clone();
        let mut folder_rows = Vec::with_capacity(options.len());
        for (ix, opt) in options.into_iter().enumerate() {
            let path = opt.path.clone();
            let handle = view.focus_stop(FirstRunFocusId::FolderOption(ix), cx);
            let icon = if opt.is_git_repo {
                git_branch_icon(theme.fg_faint, px(14.0)).into_any_element()
            } else {
                folder_open_icon(theme.fg_faint, px(14.0)).into_any_element()
            };
            folder_rows.push(
                div()
                    .id(("fr-folder", ix))
                    .track_focus(&handle)
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .h(px(32.0))
                    .px(theme.spacing.s8)
                    .bg(theme.surface)
                    .border(theme.borders.thin)
                    .border_color(theme.line)
                    .rounded(theme.radii.sm)
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg)
                    .hover(|s| s.bg(theme.hover).border_color(theme.line_strong))
                    .focus_visible(|s| s.shadow(vec![theme.focus_ring_shadow()]))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.input.selected_folder = Some(path.clone());
                        cx.emit(FirstRunEvent::SelectFolder(path.clone()));
                        cx.notify();
                    }))
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.fonts.mono.clone())
                            .truncate()
                            .child(opt.display_path),
                    )
                    .when_some(opt.branch, |this, branch| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(branch),
                        )
                    })
                    .child(arrow_right_icon(theme.fg_faint, px(14.0))),
            );
        }

        let browse_handle = view.focus_stop(FirstRunFocusId::BrowseFolder, cx);
        let browse_row = div()
            .id("fr-browse-folder")
            .track_focus(&browse_handle)
            .tab_index(0)
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(32.0))
            .px(theme.spacing.s8)
            .bg(theme.surface)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .rounded(theme.radii.sm)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg)
            .hover(|s| s.bg(theme.hover).border_color(theme.line_strong))
            .focus_visible(|s| s.shadow(vec![theme.focus_ring_shadow()]))
            .on_click(cx.listener(|_this, _, _window, cx| {
                cx.emit(FirstRunEvent::BrowseFolder);
            }))
            .child(folder_open_icon(theme.fg_faint, px(14.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t!("settings-first-run-steps-folder-browse-row")),
            )
            .child(KbdGroup::new(["Ctrl", "O"]));

        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-first-run-steps-folder-hint")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s2)
                    .children(folder_rows)
                    .child(browse_row),
            )
            .into_any_element()
    };

    render_step_row(done, true, false, title, body, theme)
}

pub(super) fn render_import_step(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> AnyElement {
    let sources = view.input.import_sources.clone();
    let any_imported = !sources.is_empty() && sources.iter().all(|s| s.imported);

    let title = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(theme.spacing.s6)
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("settings-first-run-steps-import-title")),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("settings-first-run-steps-optional-hint")),
        )
        .into_any_element();

    let body = if sources.is_empty() {
        let import_btn = Button::new(
            "fr-open-import",
            t!("settings-first-run-steps-import-button"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(|_this, _, _window, cx| {
            cx.emit(FirstRunEvent::OpenImport);
        }))
        .into_any_element();
        let import_el = focus_stop_wrap(
            FirstRunFocusId::OpenImport,
            view,
            theme.radii.md,
            theme,
            cx,
            import_btn,
        );
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.s8)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-first-run-steps-import-none-hint")),
            )
            .child(import_el)
            .into_any_element()
    } else {
        let mut entries = Vec::with_capacity(sources.len());
        for (ix, src) in sources.into_iter().enumerate() {
            let src_id = src.id.clone();
            let action_el = if src.imported {
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.green)
                    .child(t!("settings-first-run-steps-import-done-label"))
                    .into_any_element()
            } else {
                let btn = Button::new(
                    ("fr-review-import", ix),
                    t!("settings-first-run-steps-import-review-button"),
                )
                .small()
                .on_click(cx.listener(move |_this, _, _window, cx| {
                    cx.emit(FirstRunEvent::ReviewImport(src_id.clone()));
                }))
                .into_any_element();
                focus_stop_wrap(
                    FirstRunFocusId::ReviewImport(ix),
                    view,
                    theme.radii.md,
                    theme,
                    cx,
                    btn,
                )
            };
            entries.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s12)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_13)
                            .text_color(theme.fg_dim)
                            .child(t!(
                                "settings-first-run-steps-import-found-hint",
                                name = src.name.to_string(),
                                summary = src.summary.to_string()
                            )),
                    )
                    .child(action_el),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .children(entries)
            .into_any_element()
    };

    render_step_row(any_imported, true, true, title, body, theme)
}
