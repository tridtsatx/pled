//! Styling of [`LockBadge`] into ratatui spans.

use pled_harness_app::lock::LockBadge;
use pled_harness_render::Theme;
use ratatui::style::Style;
use ratatui::text::Span;

pub fn badge_style(badge: LockBadge, theme: &Theme) -> Style {
    if badge.locked {
        theme.yellow
    } else {
        theme.cyan
    }
}

/// The badge, with the drop count appended in faint when notices were
/// lost — a queue that quietly ate something must say so.
pub fn badge_spans(badge: LockBadge, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(badge.label(), badge_style(badge, theme))];
    if badge.dropped > 0 {
        spans.push(Span::styled(
            format!(" (+{} dropped)", badge.dropped),
            theme.faint,
        ));
    }
    spans
}
