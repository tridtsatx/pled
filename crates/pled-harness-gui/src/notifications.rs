//! Native OS notifications for unfocused standalone windows (`ui.desktop_notifications`).
//!
//! Delivery is strictly gated off by default, when the window is already active, and whenever
//! the panel runs inside [`Hosting::Embedded`]. Shown notifications are tracked in a bounded
//! queue so window activation, dismissal, and notification clicks clean up cleanly.

use std::collections::VecDeque;
use std::rc::Rc;

use gpui::{App, SharedString, SystemNotification, SystemNotificationResponse, Window, WindowId};
use pled_harness_i18n::t;
use pled_harness_types::SessionId;

use crate::embed::Hosting;
use crate::window_title::truncate_chars;

/// Maximum number of shown notifications retained for click routing and dismissal.
pub const MAX_TRACKED_NOTIFICATIONS: usize = 64;

/// Maximum number of live window click handlers retained in [`NotificationCenter`].
pub const MAX_NOTIFICATION_HANDLERS: usize = 64;

/// Maximum length (in Unicode scalar values) for notification titles.
pub const MAX_NOTIFICATION_TITLE_CHARS: usize = 80;

/// Maximum length (in Unicode scalar values) for notification bodies.
pub const MAX_NOTIFICATION_BODY_CHARS: usize = 180;

const TAG_PREFIX: &str = "pled-session:";

type WindowNotificationHandler = Rc<dyn Fn(SessionId, &mut App) -> bool>;

/// Reason a session asks for a native OS notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationKind {
    TurnFinished,
    NeedsAttention,
    TurnFailed,
}

/// Inputs required to post a session notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRequest {
    pub session_id: SessionId,
    pub session_title: String,
    pub body: String,
    pub kind: NotificationKind,
}

/// Resolved destination when the user activates a system notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationClick {
    pub session_id: SessionId,
    pub window_id: Option<WindowId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TrackedEntry {
    tag: String,
    session_id: SessionId,
    window_id: Option<WindowId>,
}

/// Global bounded tracker and click router for native OS notifications.
#[derive(Default)]
pub struct NotificationCenter {
    installed: bool,
    entries: VecDeque<TrackedEntry>,
    handlers: Vec<(WindowId, WindowNotificationHandler)>,
}

impl gpui::Global for NotificationCenter {}

/// Pure gating rule: notifications fire only when `ui.desktop_notifications` is enabled,
/// the UI is not embedded in a host application, and the target window is not active.
pub fn should_notify(enabled: bool, is_embedded: bool, is_window_active: bool) -> bool {
    enabled && !is_embedded && !is_window_active
}

/// Stable notification tag for `session_id` (re-posting replaces the previous one).
pub fn notification_tag(session_id: &SessionId) -> String {
    format!("{TAG_PREFIX}{}", session_id.as_str())
}

/// Extracts the [`SessionId`] encoded in a notification tag created by [`notification_tag`].
pub fn parse_notification_tag(tag: &str) -> Option<SessionId> {
    let raw = tag.strip_prefix(TAG_PREFIX)?;
    (!raw.is_empty()).then(|| SessionId::new(raw))
}

/// Builds the OS [`SystemNotification`] payload for `request`.
pub fn format_notification(request: &NotificationRequest) -> SystemNotification {
    let raw_session = request.session_title.trim();
    let session_label = if raw_session.is_empty() {
        request.session_id.as_str()
    } else {
        raw_session
    };
    let session = truncate_chars(session_label, MAX_NOTIFICATION_TITLE_CHARS);
    let title = match request.kind {
        NotificationKind::TurnFinished => t!("shell-notify-turn-finished-title", session = session),
        NotificationKind::NeedsAttention => {
            t!("shell-notify-needs-attention-title", session = session)
        }
        NotificationKind::TurnFailed => t!("shell-notify-turn-failed-title", session = session),
    };
    let trimmed_body = request.body.trim();
    let body = if trimmed_body.is_empty() {
        match request.kind {
            NotificationKind::TurnFinished => t!("shell-notify-turn-finished-body"),
            NotificationKind::NeedsAttention => t!("shell-notify-needs-attention-body"),
            NotificationKind::TurnFailed => t!("shell-notify-turn-failed-body"),
        }
    } else {
        truncate_chars(trimmed_body, MAX_NOTIFICATION_BODY_CHARS)
    };
    SystemNotification {
        tag: SharedString::from(notification_tag(&request.session_id)),
        title: SharedString::from(truncate_chars(&title, MAX_NOTIFICATION_TITLE_CHARS)),
        body: SharedString::from(body),
        actions: Vec::new(),
    }
}

fn ensure_center(cx: &mut App) -> &mut NotificationCenter {
    if !cx.has_global::<NotificationCenter>() {
        cx.set_global(NotificationCenter::default());
    }
    cx.global_mut::<NotificationCenter>()
}

/// Registers `cx.on_system_notification_response` at most once (called from `standalone::launch`).
pub fn install_response_handler(cx: &mut App) {
    let should_install = {
        let center = ensure_center(cx);
        if center.installed {
            false
        } else {
            center.installed = true;
            true
        }
    };
    if should_install {
        cx.on_system_notification_response(|response, cx| {
            handle_response(response, cx);
        });
    }
}

/// Registers a click handler for `window_id`. Returning `false` from `handler` signals that
/// the owning view is gone and prunes the entry.
pub fn register_window_handler(
    window_id: WindowId,
    handler: impl Fn(SessionId, &mut App) -> bool + 'static,
    cx: &mut App,
) {
    let center = ensure_center(cx);
    center.handlers.retain(|(id, _)| *id != window_id);
    if center.handlers.len() >= MAX_NOTIFICATION_HANDLERS {
        center.handlers.remove(0);
    }
    center.handlers.push((window_id, Rc::new(handler)));
}

/// Removes the click handler registered for `window_id`.
pub fn unregister_window_handler(window_id: WindowId, cx: &mut App) {
    if cx.has_global::<NotificationCenter>() {
        cx.global_mut::<NotificationCenter>()
            .handlers
            .retain(|(id, _)| *id != window_id);
    }
}

/// Posts a system notification if allowed by [`should_notify`], tracking its tag in a bounded
/// queue. Returns `true` when posted.
pub fn notify_if_allowed(
    enabled: bool,
    is_embedded: bool,
    window: &Window,
    request: &NotificationRequest,
    cx: &mut App,
) -> bool {
    if !should_notify(enabled, is_embedded, window.is_window_active()) {
        return false;
    }
    let window_id = window.window_handle().window_id();
    let notification = format_notification(request);
    let tag = notification.tag.to_string();
    let evicted = {
        let center = ensure_center(cx);
        center.entries.retain(|entry| entry.tag != tag);
        let evicted = (center.entries.len() >= MAX_TRACKED_NOTIFICATIONS)
            .then(|| center.entries.pop_front())
            .flatten();
        center.entries.push_back(TrackedEntry {
            tag,
            session_id: request.session_id.clone(),
            window_id: Some(window_id),
        });
        evicted
    };
    if let Some(old) = evicted {
        cx.dismiss_system_notification(&old.tag).detach();
    }
    cx.show_system_notification(notification);
    true
}

/// Posts a system notification using [`Hosting`] to guarantee embedded panels never invoke
/// platform notification APIs.
pub(crate) fn notify_for_hosting(
    enabled: bool,
    hosting: &Hosting,
    window: &Window,
    request: &NotificationRequest,
    cx: &mut App,
) -> bool {
    notify_if_allowed(enabled, hosting.host().is_some(), window, request, cx)
}

/// Dismisses the tracked notification for `session_id`, if any. Returns `true` if one was tracked.
pub fn dismiss_session(session_id: &SessionId, cx: &mut App) -> bool {
    let tag = notification_tag(session_id);
    let removed = if cx.has_global::<NotificationCenter>() {
        let center = cx.global_mut::<NotificationCenter>();
        let before = center.entries.len();
        center.entries.retain(|entry| entry.tag != tag);
        center.entries.len() != before
    } else {
        false
    };
    if removed {
        cx.dismiss_system_notification(&tag).detach();
    }
    removed
}

/// Dismisses every tracked notification belonging to `window_id` (for example on window focus).
/// Returns how many notifications were dismissed.
pub fn dismiss_for_window(window_id: WindowId, cx: &mut App) -> usize {
    let tags: Vec<String> = if cx.has_global::<NotificationCenter>() {
        let center = cx.global_mut::<NotificationCenter>();
        let mut removed = Vec::new();
        let mut kept = VecDeque::with_capacity(center.entries.len());
        while let Some(entry) = center.entries.pop_front() {
            if entry.window_id == Some(window_id) {
                removed.push(entry.tag);
            } else {
                kept.push_back(entry);
            }
        }
        center.entries = kept;
        removed
    } else {
        Vec::new()
    };
    let count = tags.len();
    for tag in tags {
        cx.dismiss_system_notification(&tag).detach();
    }
    count
}

/// Handles a platform notification activation: clears tracking, dismisses the OS notification,
/// invokes the matching window's handler with the session ID, and activates that window.
pub fn handle_response(
    response: SystemNotificationResponse,
    cx: &mut App,
) -> Option<NotificationClick> {
    let (click, candidates) = {
        let center = ensure_center(cx);
        let removed = center
            .entries
            .iter()
            .position(|entry| entry.tag == response.tag.as_ref())
            .and_then(|ix| center.entries.remove(ix));
        let click = match removed {
            Some(entry) => NotificationClick {
                session_id: entry.session_id,
                window_id: entry.window_id,
            },
            None => {
                let session_id = parse_notification_tag(response.tag.as_ref())?;
                NotificationClick {
                    session_id,
                    window_id: None,
                }
            }
        };
        let mut ordered = Vec::with_capacity(center.handlers.len());
        if let Some(preferred) = click.window_id {
            for (wid, handler) in &center.handlers {
                if *wid == preferred {
                    ordered.push((*wid, handler.clone()));
                }
            }
        }
        for (wid, handler) in &center.handlers {
            if Some(*wid) != click.window_id {
                ordered.push((*wid, handler.clone()));
            }
        }
        (click, ordered)
    };

    cx.dismiss_system_notification(response.tag.as_ref())
        .detach();

    let mut matched_window = click.window_id;
    let mut dead_windows = Vec::new();
    for (wid, handler) in candidates {
        if handler(click.session_id.clone(), cx) {
            matched_window = Some(wid);
            break;
        }
        dead_windows.push(wid);
    }
    if !dead_windows.is_empty() && cx.has_global::<NotificationCenter>() {
        cx.global_mut::<NotificationCenter>()
            .handlers
            .retain(|(wid, _)| !dead_windows.contains(wid));
    }
    if let Some(target_wid) = matched_window
        && let Some(handle) = cx
            .windows()
            .into_iter()
            .find(|handle| handle.window_id() == target_wid)
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
    Some(NotificationClick {
        session_id: click.session_id,
        window_id: matched_window,
    })
}

/// Whether `session_id` currently has a tracked notification.
pub fn is_tracked(session_id: &SessionId, cx: &App) -> bool {
    let tag = notification_tag(session_id);
    cx.try_global::<NotificationCenter>()
        .is_some_and(|center| center.entries.iter().any(|entry| entry.tag == tag))
}

/// Number of currently tracked notifications.
pub fn tracked_count(cx: &App) -> usize {
    cx.try_global::<NotificationCenter>()
        .map_or(0, |center| center.entries.len())
}

#[cfg(test)]
#[path = "notifications_tests.rs"]
mod notifications_tests;
