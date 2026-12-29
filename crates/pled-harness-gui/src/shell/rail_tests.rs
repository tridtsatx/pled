use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Bounds, Context, IntoElement, Pixels, Render, ScrollHandle, TestAppContext, Window, canvas,
    div, px,
};
use pled_harness_app::state::{FilesState, RailState};
use pled_harness_types::{AgentId, AgentInfo, AgentKind, AgentStatus, Effort, ModelRoute};

use super::*;
use crate::theme::{Theme, ThemeMode};
use crate::widgets::{Card, CodeBlock};

type Anchors = Rc<RefCell<HashMap<AgentId, Bounds<Pixels>>>>;

struct Overview {
    rail: RailState,
    files: FilesState,
    scroll: ScrollHandle,
    anchors: Anchors,
    collapsed: RailCollapsed,
}

impl Render for Overview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let noop: UiCallback = Rc::new(|_, _| {});
        let model = RailModel {
            rail: &self.rail,
            models: &[],
            usage: Default::default(),
            files: &self.files,
            rate_limits: &[],
            provider_wait: None,
            phase_elapsed_ms: 0,
            turn_elapsed_ms: Some(1_000),
            turn_active: true,
            active_detail: None,
            width: px(300.0),
            scroll_handle: self.scroll.clone(),
            peek_anchors: self.anchors.clone(),
            collapsed: &self.collapsed,
        };
        let actions = RailActions {
            on_toggle_card: Rc::new(|_, _, _, _| {}),
            on_open_detail: Rc::new(|_, _, _| {}),
            on_peek_agent: Rc::new(|_, _, _| {}),
            on_open_context: noop.clone(),
            on_load_agents: noop,
        };
        // The shell's chain: a row holding the center pane and the rail's resize wrapper.
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(div().flex_1())
            .child(
                div()
                    .relative()
                    .h_full()
                    .flex_shrink_0()
                    .child(render_rail_overview(model, actions, cx)),
            )
    }
}

fn agent(id: AgentId, started_at_ms: u64) -> AgentInfo {
    AgentInfo {
        name: id.as_str().to_string(),
        kind: if id.is_main() {
            AgentKind::Main
        } else {
            AgentKind::Sub
        },
        id,
        status: AgentStatus::Thinking,
        activity: Some("thinking".to_string()),
        started_at_ms,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("provider", "model"),
        effort: Effort::Low,
        parent: None,
        summary: None,
        error: None,
    }
}

/// More agents than the window holds: every row, the newest (last) one too, can be
/// scrolled into view. A card used to shrink to the viewport (it clips, so its
/// minimum height is zero) and cut its last rows with nothing left to scroll, which
/// read as a missing subagent.
#[gpui::test]
fn every_agent_row_is_reachable_in_a_long_list(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let mut rail = RailState::default();
    rail.upsert_agent(agent(AgentId::main(), 0));
    for ix in 1..=60u64 {
        rail.upsert_agent(agent(AgentId::new(format!("agt_sub{ix}")), ix));
    }
    let scroll = ScrollHandle::new();
    let anchors: Anchors = Rc::default();
    let window = cx.add_window({
        let scroll = scroll.clone();
        let anchors = anchors.clone();
        move |_, _| Overview {
            rail,
            files: FilesState::default(),
            scroll,
            anchors,
            collapsed: RailCollapsed::default(),
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();

    let viewport = scroll.bounds();
    let max_scroll = scroll.max_offset().y;
    assert!(viewport.size.height > px(0.0), "the column was laid out");
    let anchors = anchors.borrow();
    assert_eq!(anchors.len(), 60, "one row per subagent");
    let last = anchors[&AgentId::new("agt_sub60")];
    assert!(
        last.bottom() <= viewport.bottom() + max_scroll,
        "the last row ends at {:?}, the column scrolls to {:?}",
        last.bottom(),
        viewport.bottom() + max_scroll
    );
}

/// How many subagent rows the overview paints when `collapsed` is the shell's set, in a
/// window of its own: a fresh one has no element state, as after a trip into a detail.
fn drawn_subagent_rows(cx: &mut TestAppContext, collapsed: RailCollapsed) -> usize {
    let mut rail = RailState::default();
    rail.upsert_agent(agent(AgentId::main(), 0));
    for ix in 1..=3u64 {
        rail.upsert_agent(agent(AgentId::new(format!("agt_sub{ix}")), ix));
    }
    let anchors: Anchors = Rc::default();
    let window = cx.add_window({
        let anchors = anchors.clone();
        move |_, _| Overview {
            rail,
            files: FilesState::default(),
            scroll: ScrollHandle::new(),
            anchors,
            collapsed,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    anchors.borrow().len()
}

/// A card the user collapsed stays collapsed when the overview is drawn again from
/// scratch (a detail panel replaced it and the user went back): the set lives in the shell.
#[gpui::test]
fn a_collapsed_card_stays_collapsed_when_the_overview_comes_back(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    assert_eq!(drawn_subagent_rows(cx, RailCollapsed::default()), 3);
    let mut collapsed = RailCollapsed::default();
    collapsed.set_open("rail-card-agents", false);
    assert_eq!(drawn_subagent_rows(cx, collapsed.clone()), 0);
    assert_eq!(drawn_subagent_rows(cx, collapsed.clone()), 0);
    collapsed.set_open("rail-card-agents", true);
    assert_eq!(drawn_subagent_rows(cx, collapsed), 3);
}

/// A detail-like scroll view: a collapsed card above a long code page, with
/// probes between them to measure what each child got.
struct ScrollBody {
    lines: usize,
    scroll: ScrollHandle,
    probes: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    /// The code block's sideways scroll handle, taken while drawing.
    x_scroll: Rc<RefCell<Option<ScrollHandle>>>,
}

impl Render for ScrollBody {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let x_scroll = self.x_scroll.borrow_mut().get_or_insert_default().clone();
        let probe = |ix: usize| {
            let probes = self.probes.clone();
            canvas(
                move |bounds, _, _| probes.borrow_mut()[ix] = bounds,
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(1.0))
            .flex_shrink_0()
        };
        let code: String = (1..=self.lines)
            .map(|n| format!("line {n} {}\n", "x".repeat(600)))
            .collect();
        div().size_full().flex().flex_col().child(rail_scroll_view(
            "test-scroll",
            "test-vbar",
            &self.scroll,
            div()
                .flex()
                .flex_col()
                .child(probe(0))
                .child(
                    Card::new("test-collapsed", "Background")
                        .count("25")
                        .open(false),
                )
                .child(probe(1))
                .when(self.lines > 0, |this| {
                    this.child(
                        CodeBlock::new("test-code", code)
                            .lang_hint("notes.md")
                            .x_scroll_probe(x_scroll.clone())
                            .show_header(false),
                    )
                })
                .child(probe(2)),
        ))
    }
}

fn draw_scroll_body(cx: &mut TestAppContext, lines: usize) -> (ScrollHandle, [Bounds<Pixels>; 3]) {
    let scroll = ScrollHandle::new();
    let probes = Rc::new(RefCell::new([Bounds::default(); 3]));
    let window = cx.add_window({
        let scroll = scroll.clone();
        let probes = probes.clone();
        move |_, _| ScrollBody {
            lines,
            scroll,
            probes,
            x_scroll: Rc::default(),
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let probes = *probes.borrow();
    (scroll, probes)
}

/// A code page whose lines are wider than the column scrolls sideways inside the rail's
/// vertical scroll view.
#[gpui::test]
fn long_code_lines_scroll_sideways_in_the_rail(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let x_scroll = Rc::new(RefCell::new(None));
    let window = cx.add_window({
        let x_scroll = x_scroll.clone();
        move |_, _| ScrollBody {
            lines: 300,
            scroll: ScrollHandle::new(),
            probes: Rc::default(),
            x_scroll,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let x = x_scroll.borrow().clone().expect("the body was drawn");
    assert!(
        x.max_offset().x > px(100.0),
        "the lines overflow the column: {:?} (viewport {:?})",
        x.max_offset(),
        x.bounds()
    );
}

/// The rail's scroll views keep every child at its own height: a collapsed card keeps
/// its header's height, a file page keeps all its lines, and the view scrolls to the end.
/// Both used to shrink to fit the viewport (a squeezed header, a file cut at line 41).
#[gpui::test]
fn rail_scroll_views_keep_children_whole_and_scroll_to_the_end(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let (_, roomy) = draw_scroll_body(cx, 0);
    let header_h = roomy[1].top() - roomy[0].bottom();
    assert!(
        header_h > px(10.0),
        "a collapsed card is its header, got {header_h:?}"
    );

    let lines = 300;
    let (scroll, probes) = draw_scroll_body(cx, lines);
    assert_eq!(
        probes[1].top() - probes[0].bottom(),
        header_h,
        "a collapsed card keeps its header height when the content overflows"
    );
    let row_h = cx.update(|cx| cx.theme().components.code_block.row_height);
    let code_h = probes[2].top() - probes[1].bottom();
    assert!(
        code_h >= row_h * lines as f32,
        "all {lines} lines laid out: {code_h:?}"
    );
    let viewport = scroll.bounds();
    assert!(
        probes[2].bottom() <= viewport.bottom() + scroll.max_offset().y,
        "the end of the page is reachable"
    );
}

/// `MarkdownView::code` inside `rail_scroll_view` keeps every line laid out so the rail scrolls
/// vertically to the end and never squashes the code block.
#[gpui::test]
fn markdown_code_view_keeps_all_lines_in_rail_scroll(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let lines = 300;
    let source: String = (0..lines)
        .map(|i| format!("let line_{i} = \"{}\";\n", "x".repeat(120)))
        .collect();
    let scroll = ScrollHandle::new();
    let probes = Rc::new(RefCell::new([Bounds::default(); 2]));
    let md_view = cx.new(|cx| {
        crate::markdown::MarkdownView::code(
            "rail-test-md-code",
            source,
            Some("test.rs".into()),
            true,
            1,
            cx,
        )
    });

    struct CodeScrollBody {
        scroll: ScrollHandle,
        probes: Rc<RefCell<[Bounds<Pixels>; 2]>>,
        view: gpui::Entity<crate::markdown::MarkdownView>,
    }

    impl Render for CodeScrollBody {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let probe = |ix: usize| {
                let probes = self.probes.clone();
                canvas(
                    move |bounds, _, _| probes.borrow_mut()[ix] = bounds,
                    |_, _, _, _| {},
                )
                .w_full()
                .h(px(1.0))
            };
            div()
                .w(px(280.0))
                .h(px(400.0))
                .flex()
                .flex_col()
                .child(rail_scroll_view(
                    "test-md-rail-scroll",
                    "test-md-rail-vbar",
                    &self.scroll,
                    div()
                        .flex()
                        .flex_col()
                        .child(probe(0))
                        .child(self.view.clone())
                        .child(probe(1)),
                ))
        }
    }

    let window = cx.add_window({
        let scroll = scroll.clone();
        let probes = probes.clone();
        move |_, _| CodeScrollBody {
            scroll,
            probes,
            view: md_view,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let probes = *probes.borrow();
    let row_h = cx.update(|cx| cx.theme().components.code_block.row_height);
    let code_h = probes[1].top() - probes[0].bottom();
    assert!(
        code_h >= row_h * lines as f32,
        "expected >= {:?}, got {code_h:?}",
        row_h * lines as f32
    );
    assert!(scroll.max_offset().y > px(100.0));
}
