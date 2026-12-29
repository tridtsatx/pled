//! Render implementation and pane composition helpers for [`Shell`].

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Pixels, Render, Window, deferred, div, point, px};
use pled_harness_config::registry::SettingsTab;

use crate::files::links::{FileKind, file_kind, file_url};
use crate::theme::ActiveTheme as _;
use crate::transcript::web_previews::PreviewState;
use crate::widgets::spoiler_frame_driver;

use super::context_popover::SubscriptionPanel;
use super::effort_popover::render_effort_popover;
use super::keymap::SHELL_KEY_CONTEXT;
use super::layout::{ActiveView, DockLayout, RailDetail};
use super::overlays::{
    ActiveOverlay, apply_session_spoilers, build_session_entries, render_drawer_layer,
};
use super::rail::{RailActions, RailModel, render_rail_overview};
use super::rail_detail::{RailDetailActions, RailDetailModel, render_rail_detail};
use super::rail_find::{RailFindView, scroll_rail_find_on_next_frame};
use super::root::Shell;
use super::sidebar::{SidebarActions, SidebarModel, render_sidebar_with_usage};
use super::topbar::{TopBarActions, TopBarModel, render_context_popover, render_topbar};

impl Shell {
    fn render_sidebar_element(&self, is_drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let app = self.app.read(cx);
        let mut entries = build_session_entries(app);
        apply_session_spoilers(&mut entries, &self.session_spoilers);
        let weak = cx.weak_entity();
        let w_new = weak.clone();
        let w_find = weak.clone();
        let w_settings = weak.clone();
        let w_usage = weak.clone();
        let w_close = weak.clone();
        let w_menu = weak.clone();
        let w_project = weak.clone();

        render_sidebar_with_usage(
            SidebarModel {
                entries: &entries,
                pinned_projects: &self.pinned_projects,
                selection: &self.sidebar_selection,
                connection: &app.core.connection,
                daemon_version: app.daemon_info.version.as_deref(),
                remote: app.remote().map(crate::remote::RemoteHost::name),
                is_drawer,
                scroll_handle: self.sidebar_scroll.clone(),
            },
            SidebarActions {
                on_row_click: Rc::new(move |click, window, cx| {
                    if let Some(shell) = weak.upgrade() {
                        shell.update(cx, |this, cx| this.on_sidebar_row_click(click, window, cx));
                    }
                }),
                on_project_menu: Rc::new(move |(cwd, position), window, cx| {
                    if let Some(shell) = w_project.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.open_project_menu(cwd, position, window, cx)
                        });
                    }
                }),
                on_session_menu: Rc::new(move |(id, position), window, cx| {
                    if let Some(shell) = w_menu.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.open_session_menu(id, position, window, cx)
                        });
                    }
                }),
                on_new_session: Rc::new(move |window, cx| {
                    if let Some(shell) = w_new.upgrade() {
                        shell.update(cx, |this, cx| this.trigger_new_session(window, cx));
                    }
                }),
                on_find_session: Rc::new(move |window, cx| {
                    if let Some(shell) = w_find.upgrade() {
                        shell.update(cx, |this, cx| this.open_sessions(window, cx));
                    }
                }),
                on_open_settings: Rc::new(move |window, cx| {
                    if let Some(shell) = w_settings.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.open_settings(SettingsTab::Appearance, window, cx);
                        });
                    }
                }),
                on_close_drawer: is_drawer.then(|| {
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        if let Some(shell) = w_close.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.drawer = None;
                                this.focus_active_surface(window, cx);
                                cx.notify();
                            });
                        }
                    }) as Rc<dyn Fn(&mut Window, &mut App)>
                }),
            },
            Some(Rc::new(move |window, cx| {
                if let Some(shell) = w_usage.upgrade() {
                    shell.update(cx, |this, cx| this.open_usage_view(window, cx));
                }
            })),
            cx,
        )
    }

    /// The docked rail with its resize handles: the overview, and the detail replacing it or
    /// (`layout.rail_split`) docked beside it with a handle of its own.
    fn render_rail_element(&self, layout: &DockLayout, cx: &mut Context<Self>) -> AnyElement {
        let width = px(layout.rail_w);
        let app = self.app.read(cx);
        let rate_limits = current_provider_rate_limits(app);
        let weak_det = cx.weak_entity();
        let weak_peek = cx.weak_entity();
        let weak_ctx = cx.weak_entity();
        let weak_toggle = cx.weak_entity();
        let app_for_agents = self.app.clone();

        let overview = render_rail_overview(
            RailModel {
                rail: &app.core.session.rail,
                models: &app.core.models,
                usage: super::usage_meters::meter_usage(app),
                files: &app.core.session.files,
                rate_limits,
                provider_wait: app.core.session.provider_wait.as_ref(),
                phase_elapsed_ms: app.core.session.phase_elapsed_ms,
                turn_elapsed_ms: app.core.turn_elapsed_at(std::time::Instant::now()),
                turn_active: app.core.session.turn_active,
                active_detail: self.rail_detail.as_ref(),
                width,
                scroll_handle: self.rail_scroll.clone(),
                peek_anchors: self.peek_anchors.clone(),
                collapsed: &self.rail_collapsed,
            },
            RailActions {
                on_toggle_card: Rc::new(move |card, open, _, cx| {
                    if let Some(shell) = weak_toggle.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.rail_collapsed.set_open(card, open);
                            cx.notify();
                        });
                    }
                }),
                on_open_detail: Rc::new(move |detail, window, cx| {
                    if let Some(shell) = weak_det.upgrade() {
                        shell.update(cx, |this, cx| this.open_rail_detail(detail, window, cx));
                    }
                }),
                on_peek_agent: Rc::new(move |agent, window, cx| {
                    if let Some(shell) = weak_peek.upgrade() {
                        shell.update(cx, |this, cx| this.open_agent_peek(agent, window, cx));
                    }
                }),
                on_load_agents: Rc::new(move |_, cx| {
                    app_for_agents.update(cx, |app, cx| {
                        app.dispatch_ui_action(pled_harness_app::action::Action::LoadAgents, cx);
                    });
                }),
                on_open_context: Rc::new(move |window, cx| {
                    if let Some(shell) = weak_ctx.upgrade() {
                        shell.update(cx, |this, cx| this.open_context_view(window, cx));
                    }
                }),
            },
            cx,
        );

        let Some(detail) = &self.rail_detail else {
            return self.wrap_rail_with_resize_handle(overview, cx);
        };

        let detail_el = self.render_rail_detail_element(
            detail,
            px(layout.rail_detail_w),
            self.webview_should_show(layout),
            cx,
        );
        if layout.rail_split {
            let overview = self.wrap_rail_with_resize_handle(overview, cx);
            let detail_el = self.wrap_detail_with_resize_handle(detail_el, cx);
            div()
                .h_full()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .child(overview)
                .child(detail_el)
                .into_any_element()
        } else {
            self.wrap_rail_with_resize_handle(detail_el, cx)
        }
    }

    fn webview_should_show(&self, layout: &DockLayout) -> bool {
        matches!(self.rail_detail, Some(RailDetail::WebPreview { .. }))
            && self.active_view == ActiveView::Chat
            && self.first_run.is_none()
            && layout.rail_docked
            && self.overlay.is_none()
            && self.drawer.is_none()
            && self.eviction_dialog.is_none()
            && self.cli_dialog.is_none()
            && self.setup_dialog.is_none()
            && self.report_dialog.is_none()
            && self.session_menu.is_none()
            && self.message_jump.is_none()
    }

    fn render_rail_detail_element(
        &self,
        detail: &RailDetail,
        width: Pixels,
        webview_visible: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file_preview = self.rail_file_preview(detail, cx);
        let file_view = self.rail_file_view.as_ref().map(|st| st.view.clone());
        let (file_content_copied, file_path_copied) = self.rail_file_copy_flags(cx);
        let webview = self.rail_webview_state(detail, webview_visible, cx);
        let app = self.app.read(cx);
        let w_back = cx.weak_entity();
        let w_stop = cx.weak_entity();
        let w_steer = cx.weak_entity();
        let w_kill = cx.weak_entity();
        let w_ack = cx.weak_entity();
        let w_filter = cx.weak_entity();
        let w_nav = cx.weak_entity();
        let w_file_nav = cx.weak_entity();
        let w_file_reload = cx.weak_entity();
        let w_file_mode = cx.weak_entity();
        let w_file_copy_content = cx.weak_entity();
        let w_file_copy_path = cx.weak_entity();
        let w_preview = cx.weak_entity();
        let w_link = cx.weak_entity();
        let w_load_older = cx.weak_entity();
        let w_rf_step = cx.weak_entity();
        let w_rf_close = cx.weak_entity();

        render_rail_detail(
            RailDetailModel {
                detail,
                rail: &app.core.session.rail,
                files: &app.core.session.files,
                panel: &app.core.session.panel,
                models: &app.core.models,
                turn_active: app.core.session.turn_active,
                task_filter: self.task_filter,
                output: app.output_viewer.as_ref(),
                file: app.file_viewer.as_ref(),
                file_view,
                file_content_copied,
                file_path_copied,
                remote_host: app.remote().map(|host| host.name()),
                file_preview,
                webview,
                steer_input: self.steer_input.clone(),
                focus_handle: self.rail_detail_focus.clone(),
                scroll_handle: self.rail_detail_scroll.clone(),
                width,
                find: Some(RailFindView {
                    state: &self.rail_find,
                    input: self.rail_find_input.clone(),
                    on_step: Rc::new(move |delta, window, cx| {
                        if let Some(shell) = w_rf_step.upgrade() {
                            shell.update(cx, |this, cx| this.step_rail_find(delta, window, cx));
                        }
                    }),
                    on_close: Rc::new(move |window, cx| {
                        if let Some(shell) = w_rf_close.upgrade() {
                            shell.update(cx, |this, cx| this.close_rail_find(window, cx));
                        }
                    }),
                }),
            },
            RailDetailActions {
                on_back: Rc::new(move |window, cx| {
                    if let Some(shell) = w_back.upgrade() {
                        shell.update(cx, |this, cx| this.close_rail_detail(window, cx));
                    }
                }),
                on_stop_agent: Rc::new(move |agent, _, cx| {
                    if let Some(shell) = w_stop.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| app.stop_agent(agent, cx));
                        });
                    }
                }),
                on_steer_agent: Rc::new(move |agent, msg, _, cx| {
                    if let Some(shell) = w_steer.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app
                                .update(cx, |app, cx| app.steer_agent(agent, msg, cx));
                        });
                    }
                }),
                on_kill_task: Rc::new(move |task, _, cx| {
                    if let Some(shell) = w_kill.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| app.kill_task(task, cx));
                        });
                    }
                }),
                on_ack_task: Rc::new(move |task, _, cx| {
                    if let Some(shell) = w_ack.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| app.ack_task(task, cx));
                        });
                    }
                }),
                on_set_task_filter: Rc::new(move |filter, _, cx| {
                    if let Some(shell) = w_filter.upgrade() {
                        shell.update(cx, |this, cx| {
                            if this.task_filter != filter {
                                this.task_filter = filter;
                                this.rail_detail_scroll.set_offset(point(px(0.0), px(0.0)));
                                cx.notify();
                            }
                        });
                    }
                }),
                on_output_nav: Rc::new(move |nav, _, cx| {
                    if let Some(shell) = w_nav.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.rail_detail_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.app.update(cx, |app, cx| app.output_viewer_go(nav, cx));
                        });
                    }
                }),
                on_file_nav: Rc::new(move |nav, _, cx| {
                    if let Some(shell) = w_file_nav.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| app.file_viewer_go(nav, cx));
                        });
                    }
                }),
                on_file_reload: Rc::new(move |_, cx| {
                    if let Some(shell) = w_file_reload.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| app.file_viewer_reload(cx));
                        });
                    }
                }),
                on_file_view_mode: Rc::new(move |mode, _, cx| {
                    if let Some(shell) = w_file_mode.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app
                                .update(cx, |app, cx| app.file_viewer_set_mode(mode, cx));
                        });
                    }
                }),
                on_file_copy_content: Rc::new(move |_, cx| {
                    if let Some(shell) = w_file_copy_content.upgrade() {
                        shell.update(cx, |this, cx| this.copy_rail_file_content(cx));
                    }
                }),
                on_file_copy_path: Rc::new(move |_, cx| {
                    if let Some(shell) = w_file_copy_path.upgrade() {
                        shell.update(cx, |this, cx| this.copy_rail_file_path(cx));
                    }
                }),
                on_preview: Rc::new(move |url, source_file, window, cx| {
                    if let Some(shell) = w_preview.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.open_web_preview(url, source_file, window, cx);
                        });
                    }
                }),
                on_open_link: Rc::new(move |link, window, cx| {
                    if let Some(shell) = w_link.upgrade() {
                        shell.update(cx, |this, cx| this.open_link(&link, window, cx));
                    }
                }),
                on_load_older_agent: Some(Rc::new(move |agent_id, _, cx| {
                    if let Some(shell) = w_load_older.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app
                                .update(cx, |app, cx| app.load_older_agent_history(agent_id, cx));
                        });
                    }
                })),
            },
            cx,
        )
    }

    /// The screenshot state of the viewed HTML file (or fallback WebView preview), if asked for.
    fn rail_file_preview(
        &self,
        detail: &RailDetail,
        cx: &mut Context<Self>,
    ) -> Option<PreviewState> {
        let url = match detail {
            RailDetail::WebPreview { url, .. } => url.clone(),
            RailDetail::Agent(_)
            | RailDetail::Task(_)
            | RailDetail::FileDiff(_)
            | RailDetail::ToolOutput(_)
            | RailDetail::File(_) => {
                let app = self.app.read(cx);
                let page = app.file_viewer.as_ref()?.page()?;
                if app.remote().is_some() || file_kind(&page.path) != FileKind::Html {
                    return None;
                }
                file_url(&page.path)
            }
        };
        let previews = self.transcript.read(cx).web_previews().clone();
        previews.update(cx, |previews, _| previews.state(&url))
    }

    fn rail_webview_state(
        &self,
        detail: &RailDetail,
        visible: bool,
        cx: &gpui::App,
    ) -> Option<super::rail_webview::WebViewPanelState> {
        let RailDetail::WebPreview { url, source_file } = detail else {
            return None;
        };
        let (shown_url, shown_source, loading, status) = {
            let slot = self.live_webview.borrow();
            match slot.as_ref() {
                Some(wv) => (
                    wv.current_url(),
                    wv.source_file()
                        .map(str::to_owned)
                        .or_else(|| source_file.clone()),
                    wv.is_loading(),
                    wv.status().clone(),
                ),
                None => (
                    url.clone(),
                    source_file.clone(),
                    false,
                    crate::webview::WebViewStatus::Fallback(pled_harness_i18n::t!(
                        "shell-rail-webview-fallback-feature"
                    )),
                ),
            }
        };
        let slot_bounds = Rc::clone(&self.live_webview);
        let slot_back = Rc::clone(&self.live_webview);
        let slot_fwd = Rc::clone(&self.live_webview);
        let slot_reload = Rc::clone(&self.live_webview);
        let slot_devtools = Rc::clone(&self.live_webview);
        let previews_fallback = self.transcript.read(cx).web_previews().clone();
        Some(super::rail_webview::WebViewPanelState {
            url: shown_url,
            source_file: shown_source,
            loading,
            status,
            visible,
            on_bounds: Rc::new(move |bounds, visible, window, _| {
                if let Some(wv) = slot_bounds.borrow_mut().as_mut() {
                    wv.sync_bounds(
                        crate::webview::WebViewBounds::from_gpui(bounds, window.scale_factor()),
                        visible,
                    );
                }
            }),
            on_back_nav: Rc::new(move |_, _| {
                if let Some(wv) = slot_back.borrow().as_ref() {
                    wv.go_back();
                }
            }),
            on_forward_nav: Rc::new(move |_, _| {
                if let Some(wv) = slot_fwd.borrow().as_ref() {
                    wv.go_forward();
                }
            }),
            on_reload: Rc::new(move |_, _| {
                if let Some(wv) = slot_reload.borrow().as_ref() {
                    wv.reload();
                }
            }),
            on_devtools: Rc::new(move |_, _| {
                if let Some(wv) = slot_devtools.borrow().as_ref() {
                    wv.toggle_devtools();
                }
            }),
            on_shoot_fallback: Rc::new(move |target_url, _, cx| {
                if crate::webview::is_allowed_preview_url(&target_url) {
                    previews_fallback.update(cx, |previews, cx| previews.shoot(target_url, cx));
                }
            }),
        })
    }

    fn render_center_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.active_view {
            ActiveView::Settings => {
                if let Some(view) = &self.settings_pane {
                    return div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .size_full()
                        .overflow_hidden()
                        .child(view.clone())
                        .into_any_element();
                }
            }
            ActiveView::Context => {
                if let Some(view) = &self.context_view {
                    return div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .size_full()
                        .overflow_hidden()
                        .child(view.clone())
                        .into_any_element();
                }
            }
            ActiveView::Usage => {
                if let Some(view) = &self.usage_view {
                    return div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .size_full()
                        .overflow_hidden()
                        .child(view.clone())
                        .into_any_element();
                }
            }
            ActiveView::Chat => {}
        }

        if let Some(first_run) = &self.first_run {
            return div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .size_full()
                .overflow_hidden()
                .child(first_run.clone())
                .into_any_element();
        }

        let is_empty = self.app.read(cx).is_empty_session() && self.transcript.read(cx).is_empty();
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(if is_empty {
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .size_full()
                    .overflow_hidden()
                    .child(self.empty_view.clone())
                    .into_any_element()
            } else {
                self.transcript.clone().into_any_element()
            })
            .child(self.composer.clone())
            .into_any_element()
    }

    fn render_active_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let overlay = self.overlay.as_ref()?;
        match overlay {
            ActiveOverlay::Palette(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::FolderPicker(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::ModelPicker(entity) => Some(
                deferred(div().absolute().inset_0().size_full().child(entity.clone()))
                    .with_priority(10)
                    .into_any_element(),
            ),
            ActiveOverlay::Sessions(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::Shortcuts(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::Selection(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::VoiceMenu(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::PasteEditor(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::PromptHistory(entity) => Some(entity.clone().into_any_element()),
            ActiveOverlay::AgentPeek { entity, .. } => Some(entity.clone().into_any_element()),
            ActiveOverlay::EffortPopover { anchor } => {
                let app = self.app.read(cx);
                let current = app.core.effort();
                let auto_effort = app.core.auto_effort();
                let supports_effort_updates = app.core.supports_effort_updates();
                let supported = app.core.supported_efforts().map(|s| s.to_vec());
                let w_sel = cx.weak_entity();
                let w_auto = cx.weak_entity();
                let w_close = cx.weak_entity();
                Some(render_effort_popover(
                    *anchor,
                    current,
                    auto_effort,
                    supports_effort_updates,
                    supported.as_deref(),
                    // Keep the popover open: the slider reports on mouse-down, which
                    // also starts a drag; Esc / click outside close it.
                    Rc::new(move |eff, _window, cx| {
                        if let Some(shell) = w_sel.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.app.update(cx, |app, cx| app.set_effort(eff, cx));
                            });
                        }
                    }),
                    Rc::new(move |mode, _window, cx| {
                        if let Some(shell) = w_auto.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.app.update(cx, |app, cx| app.set_auto_effort(mode, cx));
                            });
                        }
                    }),
                    Rc::new(move |window, cx| {
                        if let Some(shell) = w_close.upgrade() {
                            shell.update(cx, |this, cx| this.close_overlay(window, cx));
                        }
                    }),
                ))
            }
            ActiveOverlay::ContextPopover { anchor } => {
                let reset = self
                    .reset_panel_view(cx)
                    .map(|view| (view, self.reset_callbacks(cx)));
                let app = self.app.read(cx);
                let usage = &super::usage_meters::meter_usage(app);
                let rate_limits = current_provider_rate_limits(app);
                let active_model_id = app.core.model().map(|route| route.model.as_str());
                let ordered_rate_limits =
                    crate::rate_limits::order_windows_for_model(rate_limits, active_model_id);
                let model_label = app
                    .core
                    .model()
                    .map(|m| crate::format::format_composer_model_label(Some(m), &app.core.models));
                let w_ctx = cx.weak_entity();
                let w_compact = cx.weak_entity();
                let w_close = cx.weak_entity();
                Some(render_context_popover(
                    *anchor,
                    usage,
                    model_label.as_deref(),
                    SubscriptionPanel {
                        rate_windows: &ordered_rate_limits,
                        reset,
                    },
                    Rc::new(move |window, cx| {
                        if let Some(shell) = w_ctx.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.close_overlay(window, cx);
                                this.open_context_view(window, cx);
                            });
                        }
                    }),
                    Rc::new(move |window, cx| {
                        if let Some(shell) = w_compact.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.close_overlay(window, cx);
                                this.app.update(cx, |app, cx| app.compact_now(cx));
                            });
                        }
                    }),
                    Rc::new(move |window, cx| {
                        if let Some(shell) = w_close.upgrade() {
                            shell.update(cx, |this, cx| this.close_overlay(window, cx));
                        }
                    }),
                ))
            }
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.dock_layout(window, cx);
        let show_rail = self.active_view == ActiveView::Chat && self.first_run.is_none();
        let ctx_pop_open = matches!(self.overlay, Some(ActiveOverlay::ContextPopover { .. }));

        let w_side = cx.weak_entity();
        let w_rail = cx.weak_entity();
        let w_meter = cx.weak_entity();
        let w_set = cx.weak_entity();
        let w_upd = cx.weak_entity();

        let topbar = {
            let app = self.app.read(cx);
            let usage = super::usage_meters::meter_usage(app);
            let mut model = TopBarModel::from_meta(
                app.core.session.meta.as_ref(),
                &app.core.models,
                &usage,
                layout,
                ctx_pop_open,
                self.meter_bounds.clone(),
            );
            let beginner = app.is_beginner_mode();
            model.beginner_mode = beginner;
            model.title_spoilered = app
                .core
                .session
                .meta
                .as_ref()
                .is_some_and(|m| self.session_spoilers.is_spoilered(&m.id));
            model.show_rail_toggle = !beginner && show_rail && self.rail_available(&layout, cx);
            model.tps = super::usage_meters::topbar_tps(app, std::time::Instant::now());
            model.rate_limits = current_provider_rate_limits(app);
            // A paired device cannot install the host's update: no chip in a remote window.
            model.update_chip = app
                .core
                .update_status
                .as_deref()
                .filter(|_| app.remote().is_none())
                .and_then(crate::views::settings_update_logic::chip_label);
            render_topbar(
                model,
                TopBarActions {
                    on_toggle_sidebar: Rc::new(move |window, cx| {
                        if let Some(shell) = w_side.upgrade() {
                            shell.update(cx, |this, cx| this.toggle_sidebar_inner(window, cx));
                        }
                    }),
                    on_toggle_rail: Rc::new(move |_, cx| {
                        if let Some(shell) = w_rail.upgrade() {
                            shell.update(cx, |this, cx| this.toggle_rail_inner(cx));
                        }
                    }),
                    on_toggle_context_popover: Rc::new(move |window, cx| {
                        if let Some(shell) = w_meter.upgrade() {
                            shell.update(cx, |this, cx| this.toggle_context_popover(window, cx));
                        }
                    }),
                    on_open_settings: Rc::new(move |window, cx| {
                        if let Some(shell) = w_set.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.open_settings(SettingsTab::Appearance, window, cx);
                            });
                        }
                    }),
                    on_open_updates: Rc::new(move |window, cx| {
                        if let Some(shell) = w_upd.upgrade() {
                            shell.update(cx, |this, cx| {
                                this.open_settings(SettingsTab::Updates, window, cx);
                            });
                        }
                    }),
                },
                cx,
            )
        };

        let sidebar_docked = layout
            .sidebar_docked
            .then(|| self.render_sidebar_element(false, cx));
        let rail_docked =
            (show_rail && layout.rail_docked).then(|| self.render_rail_element(&layout, cx));
        if self.rail_find.is_open() && self.rail_find.pending_scroll() {
            scroll_rail_find_on_next_frame(
                &mut self.rail_find,
                self.rail_detail_scroll.clone(),
                window,
            );
        }
        let center = self.render_center_pane(cx);

        let w_dismiss = cx.weak_entity();
        let drawer_layer = if layout.sidebar_drawer {
            let content = self.render_sidebar_element(true, cx);
            Some(render_drawer_layer(
                content,
                Rc::new(move |_, cx| {
                    if let Some(shell) = w_dismiss.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.drawer = None;
                            cx.notify();
                        });
                    }
                }),
                cx,
            ))
        } else {
            None
        };

        let overlay_el = self.render_active_overlay(cx);
        self.ensure_toast_timer(cx);
        if let Some(wv) = self.live_webview.borrow_mut().as_mut() {
            wv.set_visible(self.webview_should_show(&layout));
        }
        let toasts_el = self.render_toasts_element(cx);
        let eviction_el = self.eviction_dialog.clone().map(|d| d.into_any_element());
        let cli_el = self.cli_dialog.clone().map(|d| d.into_any_element());
        let setup_el = self.setup_dialog.clone().map(|d| d.into_any_element());
        let report_el = self.report_dialog.clone().map(|d| d.into_any_element());
        let session_menu_el = self.session_menu.clone().map(|m| m.into_any_element());
        let message_jump_el = self.message_jump.clone().map(|m| m.into_any_element());
        let (bg, fg, ui_font) = {
            let theme = cx.theme();
            (theme.bg, theme.fg, theme.fonts.ui.clone())
        };

        let (topbar_spoilered, sidebar_has_spoiler) = {
            let app = self.app.read(cx);
            let topbar_spoilered = app
                .core
                .session
                .meta
                .as_ref()
                .is_some_and(|m| self.session_spoilers.is_spoilered(&m.id));
            let sidebar_has_spoiler = (layout.sidebar_docked || layout.sidebar_drawer)
                && (topbar_spoilered
                    || app
                        .core
                        .sessions
                        .iter()
                        .any(|m| self.session_spoilers.is_spoilered(&m.id)));
            (topbar_spoilered, sidebar_has_spoiler)
        };
        let animate_spoilers =
            window.is_window_active() && (topbar_spoilered || sidebar_has_spoiler);

        Self::with_conversation_actions(div().id("pled-shell-root"), cx)
            .key_context(SHELL_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(bg)
            .text_color(fg)
            .font_family(ui_font)
            .relative()
            .flex()
            .flex_row()
            .overflow_hidden()
            .capture_key_down(cx.listener(Self::capture_root_key_down))
            .on_key_down(cx.listener(Self::handle_root_key_down))
            .on_key_up(cx.listener(Self::handle_root_key_up))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_open_model_picker))
            .on_action(cx.listener(Self::on_open_sessions))
            .on_action(cx.listener(Self::on_new_session))
            .on_action(cx.listener(Self::on_open_folder))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_open_context))
            .on_action(cx.listener(Self::on_open_usage))
            .on_action(cx.listener(Self::on_open_shortcuts))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_rail))
            .on_action(cx.listener(Self::on_cycle_mode))
            .on_action(cx.listener(Self::on_cycle_effort))
            .on_action(cx.listener(Self::on_toggle_voice))
            .on_action(cx.listener(Self::on_toggle_last_tool))
            .on_action(cx.listener(Self::on_stop_or_escape))
            .on_action(cx.listener(Self::on_quit))
            .on_drag_move(cx.listener(Self::on_rail_resize_move))
            .on_drop(cx.listener(Self::on_rail_resize_drop))
            .on_drag_move(cx.listener(Self::on_detail_resize_move))
            .on_drop(cx.listener(Self::on_detail_resize_drop))
            .on_drop(cx.listener(Self::handle_root_external_paths_drop))
            .children(sidebar_docked)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(topbar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_row()
                            .overflow_hidden()
                            .child(center)
                            .children(rail_docked),
                    ),
            )
            .children(drawer_layer)
            .children(overlay_el)
            .children(toasts_el)
            .children(session_menu_el)
            .children(message_jump_el)
            .children(eviction_el)
            .children(cli_el)
            .children(setup_el)
            .children(report_el)
            .when(animate_spoilers, |this| {
                this.child(spoiler_frame_driver("shell-spoiler-driver"))
            })
    }
}

fn current_provider_rate_limits(
    app: &crate::app::AppModel,
) -> &[pled_harness_types::RateWindowInfo] {
    app.core
        .model()
        .and_then(|route| app.core.transport_rate_limits.get(&route.provider))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
