use pled_harness_app::state::Connection;
use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::super::sidebar_rows::lineage_tooltip;
use super::connection_label;
use crate::overlays::sessions::SessionEntry;

fn sample_entry(
    id: &str,
    name: Option<&str>,
    parent: Option<&str>,
    branched_from_seq: Option<u64>,
) -> SessionEntry {
    let mut meta = SessionMeta::new(
        SessionId::new(id),
        "/w".into(),
        ModelRoute::new("mock", "m"),
    );
    meta.name = name.map(str::to_owned);
    meta.parent_session = parent.map(SessionId::new);
    meta.branched_from_seq = branched_from_seq;
    SessionEntry::new(meta)
}

#[test]
fn a_remote_window_names_its_host_in_every_link_state() {
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), None),
        "1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), Some("vps")),
        "remote vps · 1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Reconnecting { attempt: 3 }, None, Some("vps")),
        "remote vps · reconnecting #3"
    );
    assert_eq!(
        connection_label(
            &Connection::Disconnected {
                reason: "relay down".to_owned()
            },
            None,
            Some("vps")
        ),
        "remote vps · disconnected"
    );
}

#[test]
fn lineage_tooltip_resolves_parent_title_or_falls_back_to_id() {
    let parent = sample_entry("ses_parent", Some("Main thread"), None, None);
    let cloned = sample_entry("ses_clone", Some("Copy"), Some("ses_parent"), None);
    let branched = sample_entry("ses_branch", Some("Alt"), Some("ses_parent"), Some(5));
    let orphan = sample_entry("ses_orphan", Some("Orphan"), Some("ses_missing"), Some(2));
    let all = vec![
        parent.clone(),
        cloned.clone(),
        branched.clone(),
        orphan.clone(),
    ];

    assert_eq!(lineage_tooltip(&parent, &all), None);
    assert_eq!(
        lineage_tooltip(&cloned, &all).as_deref(),
        Some("Cloned from Main thread")
    );
    assert_eq!(
        lineage_tooltip(&branched, &all).as_deref(),
        Some("Branched from Main thread")
    );
    assert_eq!(
        lineage_tooltip(&orphan, &all).as_deref(),
        Some("Branched from ses_missing")
    );
}

#[test]
fn lineage_tooltip_masks_spoilered_parent_title() {
    let parent = sample_entry("ses_parent", Some("Secret project"), None, None).spoilered(true);
    let cloned = sample_entry("ses_clone", Some("Copy"), Some("ses_parent"), None);
    let branched = sample_entry("ses_branch", Some("Alt"), Some("ses_parent"), Some(5));
    let all = vec![parent, cloned.clone(), branched.clone()];

    assert_eq!(
        lineage_tooltip(&cloned, &all).as_deref(),
        Some("Cloned from Hidden session")
    );
    assert_eq!(
        lineage_tooltip(&branched, &all).as_deref(),
        Some("Branched from Hidden session")
    );
}

struct DrawerScrollHarness {
    list_state: gpui::ListState,
    sidebar_scroll: gpui::ScrollHandle,
    entries: Vec<SessionEntry>,
}

impl gpui::Render for DrawerScrollHarness {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use std::rc::Rc;

        use gpui::{IntoElement, ParentElement, Styled, div, list, px};

        use super::super::overlays::render_drawer_layer;
        use super::super::sidebar_select::SidebarSelection;
        use super::{SidebarActions, SidebarModel, render_sidebar};

        let selection = SidebarSelection::default();
        let sidebar = render_sidebar(
            SidebarModel {
                entries: &self.entries,
                pinned_projects: &[],
                selection: &selection,
                connection: &Connection::Connected,
                daemon_version: Some("1.2.1"),
                remote: None,
                is_drawer: true,
                scroll_handle: self.sidebar_scroll.clone(),
            },
            SidebarActions {
                on_row_click: Rc::new(|_, _, _| {}),
                on_session_menu: Rc::new(|_, _, _| {}),
                on_project_menu: Rc::new(|_, _, _| {}),
                on_new_session: Rc::new(|_, _| {}),
                on_find_session: Rc::new(|_, _| {}),
                on_open_settings: Rc::new(|_, _| {}),
                on_close_drawer: Some(Rc::new(|_, _| {})),
            },
            cx,
        );
        let drawer = render_drawer_layer(sidebar, Rc::new(|_, _| {}), cx);

        div()
            .relative()
            .size_full()
            .child(
                list(self.list_state.clone(), |ix, _, _| {
                    div()
                        .w_full()
                        .h(px(80.0))
                        .child(format!("chat row {ix}"))
                        .into_any_element()
                })
                .size_full(),
            )
            .child(drawer)
    }
}

#[gpui::test]
fn scrolling_sidebar_drawer_does_not_scroll_chat_behind_it(cx: &mut gpui::TestAppContext) {
    use crate::theme::{Theme, ThemeMode};
    use gpui::{
        AppContext as _, ListAlignment, ListState, ScrollDelta, ScrollEvent, ScrollHandle, point,
        px,
    };

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));

    let entries = (0..40)
        .map(|i| {
            sample_entry(
                &format!("ses_{i:02}"),
                Some(&format!("Session {i}")),
                None,
                None,
            )
        })
        .collect();
    let list_state = ListState::new(40, ListAlignment::Top, px(200.0));
    let sidebar_scroll = ScrollHandle::new();

    let window = cx.add_window({
        let list_state = list_state.clone();
        let sidebar_scroll = sidebar_scroll.clone();
        move |_, _| DrawerScrollHarness {
            list_state,
            sidebar_scroll,
            entries,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();

    let sidebar_bounds = sidebar_scroll.bounds();
    assert!(
        sidebar_scroll.max_offset().y > px(0.0),
        "sidebar session list must overflow vertically (got {:?})",
        sidebar_scroll.max_offset().y
    );

    let mut cx_win = gpui::VisualTestContext::from_window(window.into(), cx);
    cx_win.simulate_event(ScrollEvent {
        position: point(sidebar_bounds.center().x, sidebar_bounds.center().y),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
        ..ScrollEvent::default()
    });
    cx_win.run_until_parked();

    assert!(
        sidebar_scroll.offset().y < px(0.0),
        "sidebar drawer should scroll (got {:?})",
        sidebar_scroll.offset().y
    );
    let top = list_state.logical_scroll_top();
    assert_eq!(top.item_ix, 0, "chat list item_ix must stay at 0");
    assert_eq!(
        top.offset_in_item,
        px(0.0),
        "chat list offset_in_item must stay at 0"
    );

    cx_win.simulate_event(ScrollEvent {
        position: point(sidebar_bounds.right() + px(40.0), sidebar_bounds.center().y),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
        ..ScrollEvent::default()
    });
    cx_win.run_until_parked();

    let top = list_state.logical_scroll_top();
    assert_eq!(
        top.item_ix, 0,
        "chat list item_ix must stay at 0 over drawer scrim"
    );
    assert_eq!(
        top.offset_in_item,
        px(0.0),
        "chat list offset_in_item must stay at 0 over drawer scrim"
    );
}
