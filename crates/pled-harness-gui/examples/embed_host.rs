//! A tiny host application with Pled Harness's panel mounted next to a pane of its own: the contract
//! an embedding app (an editor) follows.
//!
//! ```text
//! PLED_HOME=/tmp/pled-embed cargo run -p pled-harness-gui --example embed_host
//! PLED_BINARY=/path/to/pled ...   # let the panel start the daemon from this binary
//! PLED_SOCKET=/path/to/daemon.sock  # use another socket than the state dir's
//! ```
//!
//! The host owns the window, the runtime, the fonts and the theme of its own pane; Pled Harness owns
//! everything inside the panel. Nothing here is pled's app setup: no `pled_harness_gui::run`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, Window, WindowBounds, WindowOptions, div,
    hsla, px, rgb, size,
};
use pled_harness_config::Paths;
use pled_harness_gui::embed::{
    Attachment, DaemonPolicy, EmbedHost, EmbedOptions, FileTarget, HarnessPanel,
};

/// The host's side: where Pled Harness asks to open a file. Settings keep the default (pled's own
/// window).
struct ExampleHost {
    opened: Entity<HostPane>,
}

impl EmbedHost for ExampleHost {
    fn open_file(&self, target: FileTarget, _window: &mut Window, cx: &mut App) {
        let shown = match target.line {
            Some(line) => format!("{}:{line}", target.path.display()),
            None => target.path.display().to_string(),
        };
        self.opened.update(cx, |pane, cx| {
            pane.status = format!("Pled Harness asked to open {shown}");
            cx.notify();
        });
    }
}

/// Stand-in for the host's editor area.
struct HostPane {
    status: String,
    panel: Option<Entity<HarnessPanel>>,
    /// The project root and its parent: the "worktree" the button toggles between.
    roots: [PathBuf; 2],
    current_root: usize,
}

/// One of the pane's buttons; `act` runs with the pane and its panel.
type PanelAction =
    dyn Fn(&mut HostPane, &mut HarnessPanel, &mut Window, &mut Context<HarnessPanel>);

fn button(
    id: &'static str,
    label: &'static str,
    cx: &mut Context<HostPane>,
    act: impl Fn(&mut HostPane, &mut HarnessPanel, &mut Window, &mut Context<HarnessPanel>) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let act: Box<PanelAction> = Box::new(act);
    div()
        .id(id)
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(4.0))
        .bg(hsla(0.58, 0.5, 0.35, 1.0))
        .cursor_pointer()
        .child(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            let Some(panel) = this.panel.clone() else {
                return;
            };
            panel.update(cx, |panel, panel_cx| act(this, panel, window, panel_cx));
            cx.notify();
        }))
}

impl Render for HostPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let add_selection = button(
            "add-selection",
            "Add a selection to Pled Harness",
            cx,
            |_, panel, window, cx| {
                panel.add_attachment(
                    Attachment::Selection {
                        path: Some(PathBuf::from("src/lib.rs")),
                        lines: Some(10..=12),
                        text: "fn answer() -> u32 {\n    42\n}".to_owned(),
                    },
                    window,
                    cx,
                );
            },
        );
        // A host action that sends at once (queued behind a running turn).
        let review = button(
            "review",
            "Review this diff now",
            cx,
            |_, panel, window, cx| {
                panel.submit_attachment(
                    Attachment::Selection {
                        path: None,
                        lines: None,
                        text: "-    41\n+    42".to_owned(),
                    },
                    "Review this branch diff.",
                    window,
                    cx,
                );
            },
        );
        // The host's "+" button.
        let new_session = button(
            "new-session",
            "+ new session",
            cx,
            |_, panel, window, cx| {
                panel.new_session(window, cx);
            },
        );
        // The host's first worktree root changed.
        let switch_root = button(
            "switch-root",
            "Switch project root",
            cx,
            |this, panel, window, cx| {
                this.current_root = 1 - this.current_root;
                this.status = format!("project root: {}", this.roots[this.current_root].display());
                panel.set_project_root(this.roots[this.current_root].clone(), window, cx);
            },
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .bg(rgb(0x20242b))
            .text_color(rgb(0xd7dae0))
            .child("host editor area")
            .child(self.status.clone())
            .child(add_selection)
            .child(review)
            .child(new_session)
            .child(switch_root)
    }
}

/// The host window: its own pane on the left, Pled Harness's panel on the right.
struct HostWindow {
    pane: Entity<HostPane>,
    panel: Entity<HarnessPanel>,
}

impl Focusable for HostWindow {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.panel.focus_handle(cx)
    }
}

impl Render for HostWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(div().w(px(360.0)).h_full().child(self.pane.clone()))
            .child(div().flex_1().min_w_0().h_full().child(self.panel.clone()))
    }
}

fn main() -> anyhow::Result<()> {
    // The host's runtime (an editor has one from `gpui_tokio`); the panel starts none.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    let project_root = std::env::current_dir()?;

    gpui_platform::application().run(move |cx: &mut App| {
        let mut options = EmbedOptions::new(Paths::discover(), handle, project_root.clone());
        options.socket = std::env::var_os("PLED_SOCKET").map(PathBuf::from);
        if let Some(binary) = std::env::var_os("PLED_BINARY") {
            options.daemon = DaemonPolicy::Spawn {
                binary: PathBuf::from(binary),
                // The daemon works under the same home as the panel.
                home: std::env::var_os("PLED_HOME").map(PathBuf::from),
            };
        }

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
        // Opening a window is asynchronous: the task resolves once the platform has created it.
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let parent = project_root
                    .parent()
                    .map_or_else(|| project_root.clone(), PathBuf::from);
                let pane = cx.new(|_| HostPane {
                    status: "waiting for Pled Harness".to_owned(),
                    panel: None,
                    roots: [project_root.clone(), parent],
                    current_root: 0,
                });
                let host = Rc::new(ExampleHost {
                    opened: pane.clone(),
                });
                let panel = cx.new(|cx| HarnessPanel::new(options, host, window, cx));
                pane.update(cx, |pane, _| pane.panel = Some(panel.clone()));
                window.focus(&panel.focus_handle(cx), cx);
                cx.new(|_| HostWindow { pane, panel })
            },
        );
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("cannot open the window: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    drop(runtime);
    Ok(())
}
