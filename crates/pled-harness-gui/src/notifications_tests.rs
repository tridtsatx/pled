use std::cell::RefCell;
use std::rc::Rc;

use gpui::{EmptyView, SystemNotificationResponse, TestAppContext};
use pled_harness_types::SessionId;

use super::{
    MAX_TRACKED_NOTIFICATIONS, NotificationKind, NotificationRequest, dismiss_for_window,
    dismiss_session, install_response_handler, is_tracked, notification_tag, notify_if_allowed,
    parse_notification_tag, register_window_handler, should_notify, tracked_count,
    unregister_window_handler,
};
use crate::window_title::{
    APP_ID, MAX_WINDOW_TITLE_CHARS, PRODUCT, WindowTitleStatus, apply_window_title,
    format_live_title,
};

fn request(id: &str, kind: NotificationKind) -> NotificationRequest {
    NotificationRequest {
        session_id: SessionId::new(id),
        session_title: format!("Session {id}"),
        body: "Finished the requested change".to_owned(),
        kind,
    }
}

#[test]
fn gating_rules_default_off_and_suppress_when_active_or_embedded() {
    assert!(!should_notify(false, false, false));
    assert!(!should_notify(false, false, true));
    assert!(!should_notify(false, true, false));
    assert!(!should_notify(true, true, false));
    assert!(!should_notify(true, true, true));
    assert!(!should_notify(true, false, true));
    assert!(should_notify(true, false, false));
}

#[test]
fn tag_round_trips_session_id_and_rejects_invalid_tags() {
    let id = SessionId::new("ses_abc123");
    let tag = notification_tag(&id);
    assert_eq!(parse_notification_tag(&tag), Some(id));
    assert_eq!(parse_notification_tag("other:ses_abc"), None);
    assert_eq!(parse_notification_tag("pled-session:"), None);
}

#[gpui::test]
fn suppressed_when_disabled_embedded_or_window_active(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_app_identity(APP_ID, PRODUCT));
    let handle = cx.add_window(|_, _| EmptyView);
    let mut visual_cx = gpui::VisualTestContext::from_window(*handle, cx);

    // Disabled (default) while window is inactive.
    visual_cx.deactivate_window();
    let posted = visual_cx.update(|window, cx| {
        notify_if_allowed(
            false,
            false,
            window,
            &request("s1", NotificationKind::TurnFinished),
            cx,
        )
    });
    assert!(!posted);
    assert!(cx.shown_system_notifications().is_empty());

    // Enabled, but Embedded mode must never invoke OS notifications.
    let posted = visual_cx.update(|window, cx| {
        notify_if_allowed(
            true,
            true,
            window,
            &request("s2", NotificationKind::NeedsAttention),
            cx,
        )
    });
    assert!(!posted);
    assert!(cx.shown_system_notifications().is_empty());

    // Enabled and standalone, but window is active.
    visual_cx.update(|window, _| window.activate_window());
    visual_cx.run_until_parked();
    let posted = visual_cx.update(|window, cx| {
        notify_if_allowed(
            true,
            false,
            window,
            &request("s3", NotificationKind::TurnFailed),
            cx,
        )
    });
    assert!(!posted);
    assert!(cx.shown_system_notifications().is_empty());
    assert_eq!(cx.read(tracked_count), 0);
}

#[gpui::test]
fn posts_when_inactive_and_enabled_and_dismiss_clears_tracking(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_app_identity(APP_ID, PRODUCT));
    let handle = cx.add_window(|_, _| EmptyView);
    let window_id = handle.window_id();
    let mut visual_cx = gpui::VisualTestContext::from_window(*handle, cx);
    visual_cx.deactivate_window();

    let id = SessionId::new("ses_done");
    let posted = visual_cx.update(|window, cx| {
        notify_if_allowed(
            true,
            false,
            window,
            &request("ses_done", NotificationKind::TurnFinished),
            cx,
        )
    });
    assert!(posted);
    assert_eq!(cx.shown_system_notifications().len(), 1);
    assert!(cx.read(|cx| is_tracked(&id, cx)));
    assert_eq!(cx.read(tracked_count), 1);

    let dismissed = cx.update(|cx| dismiss_session(&id, cx));
    assert!(dismissed);
    assert!(!cx.read(|cx| is_tracked(&id, cx)));
    assert_eq!(cx.read(tracked_count), 0);
    assert!(cx.delivered_system_notifications().is_empty());

    // Second dismiss is a no-op.
    assert!(!cx.update(|cx| dismiss_session(&id, cx)));

    // Window dismissal clears multiple entries belonging to that window.
    visual_cx.update(|window, cx| {
        assert!(notify_if_allowed(
            true,
            false,
            window,
            &request("w1", NotificationKind::NeedsAttention),
            cx,
        ));
        assert!(notify_if_allowed(
            true,
            false,
            window,
            &request("w2", NotificationKind::TurnFailed),
            cx,
        ));
    });
    assert_eq!(cx.read(tracked_count), 2);
    assert_eq!(cx.update(|cx| dismiss_for_window(window_id, cx)), 2);
    assert_eq!(cx.read(tracked_count), 0);
}

#[gpui::test]
fn response_handler_routes_click_and_clears_tracked_id(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_app_identity(APP_ID, PRODUCT);
        install_response_handler(cx);
        // Calling twice must stay idempotent.
        install_response_handler(cx);
    });
    let handle = cx.add_window(|_, _| EmptyView);
    let window_id = handle.window_id();
    let clicked: Rc<RefCell<Vec<SessionId>>> = Rc::new(RefCell::new(Vec::new()));
    let clicked_cb = clicked.clone();
    cx.update(|cx| {
        register_window_handler(
            window_id,
            move |session_id, _cx| {
                clicked_cb.borrow_mut().push(session_id);
                true
            },
            cx,
        );
    });

    let mut visual_cx = gpui::VisualTestContext::from_window(*handle, cx);
    visual_cx.deactivate_window();
    let target_id = SessionId::new("ses_focus");
    visual_cx.update(|window, cx| {
        assert!(notify_if_allowed(
            true,
            false,
            window,
            &request("ses_focus", NotificationKind::NeedsAttention),
            cx,
        ));
    });
    assert!(cx.read(|cx| is_tracked(&target_id, cx)));

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: notification_tag(&target_id).into(),
        action_id: None,
    });

    assert_eq!(
        clicked.borrow().as_slice(),
        std::slice::from_ref(&target_id)
    );
    assert!(!cx.read(|cx| is_tracked(&target_id, cx)));
    cx.update(|cx| unregister_window_handler(window_id, cx));
}

#[gpui::test]
fn tracked_notifications_stay_bounded(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_app_identity(APP_ID, PRODUCT));
    let handle = cx.add_window(|_, _| EmptyView);
    let mut visual_cx = gpui::VisualTestContext::from_window(*handle, cx);
    visual_cx.deactivate_window();

    visual_cx.update(|window, cx| {
        for ix in 0..(MAX_TRACKED_NOTIFICATIONS + 5) {
            let id = format!("s{ix}");
            assert!(notify_if_allowed(
                true,
                false,
                window,
                &request(&id, NotificationKind::TurnFinished),
                cx,
            ));
        }
    });
    assert_eq!(cx.read(tracked_count), MAX_TRACKED_NOTIFICATIONS);
    assert!(!cx.read(|cx| is_tracked(&SessionId::new("s0"), cx)));
    assert!(cx.read(|cx| is_tracked(
        &SessionId::new(format!("s{}", MAX_TRACKED_NOTIFICATIONS + 4)),
        cx
    )));
}

#[test]
fn live_window_title_respects_flag_markers_and_length_cap() {
    let base = "Pled Harness: Warm and cozy";
    assert_eq!(
        format_live_title(
            false,
            base,
            Some("Refactor"),
            WindowTitleStatus::Running,
            None
        ),
        base
    );
    assert_eq!(
        format_live_title(true, base, None, WindowTitleStatus::Running, None),
        base
    );
    assert_eq!(
        format_live_title(true, base, Some("   "), WindowTitleStatus::Idle, None),
        base
    );

    let running = format_live_title(
        true,
        base,
        Some("Refactor\nparser"),
        WindowTitleStatus::Running,
        None,
    );
    assert!(running.starts_with("● "), "{running}");
    assert!(running.contains("Refactor parser"), "{running}");
    assert!(!running.contains('\n'), "{running}");

    let attention = format_live_title(
        true,
        base,
        Some("Deploy"),
        WindowTitleStatus::NeedsAttention,
        Some("vps"),
    );
    assert!(attention.starts_with("! "), "{attention}");
    assert!(attention.contains("Deploy"), "{attention}");
    assert!(attention.contains("vps"), "{attention}");

    let failed = format_live_title(true, base, Some("Build"), WindowTitleStatus::Failed, None);
    assert!(failed.starts_with("× "), "{failed}");

    let long = "a".repeat(300);
    let capped = format_live_title(true, base, Some(&long), WindowTitleStatus::Running, None);
    assert!(capped.chars().count() <= MAX_WINDOW_TITLE_CHARS, "{capped}");
}

#[gpui::test]
fn apply_window_title_only_updates_on_change(cx: &mut TestAppContext) {
    let handle = cx.add_window(|_, _| EmptyView);
    let mut visual_cx = gpui::VisualTestContext::from_window(*handle, cx);
    let mut last = String::new();
    let first = visual_cx.update(|window, _| apply_window_title(window, &mut last, "One"));
    let same = visual_cx.update(|window, _| apply_window_title(window, &mut last, "One"));
    let second = visual_cx.update(|window, _| apply_window_title(window, &mut last, "Two"));
    assert!(first);
    assert!(!same);
    assert!(second);
    assert_eq!(last, "Two");
}
