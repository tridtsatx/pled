//! The tab row: everything at a width that fits, a window holding the active
//! tab at one that does not.

use super::*;

fn bar(active: usize, labels: &[&str]) -> Vec<Tab> {
    labels
        .iter()
        .enumerate()
        .map(|(i, label)| Tab {
            label: (*label).to_string(),
            active: i == active,
            muted: false,
        })
        .collect()
}

const LABELS: &[&str] = &[
    "◐ Appearance (3)",
    "◆ Model",
    "⌨ Input",
    "▤ Context (12)",
    "▣ Files",
    "$ Shell",
    "⚒ Tools (4)",
    "⇄ Providers",
    "⧉ Plugins",
];

#[test]
fn a_tab_costs_its_label_padding_and_gap() {
    let tabs = bar(0, &["◐ Appearance"]);
    assert_eq!(tabs[0].width(), 12 + 3);
}

#[test]
fn a_bar_wide_enough_shows_every_tab() {
    let tabs = bar(3, LABELS);
    let total: usize = tabs.iter().map(Tab::width).sum();
    let window = window(&tabs, total, "…");
    assert_eq!(window.range, 0..tabs.len());
    assert!(!window.clipped_left && !window.clipped_right);
}

#[test]
fn a_narrow_bar_keeps_the_active_tab_and_fits_the_width() {
    for active in 0..LABELS.len() {
        let tabs = bar(active, LABELS);
        for width in [4usize, 12, 24, 38, 60, 114] {
            let window = window(&tabs, width, "…");
            assert!(
                window.range.contains(&active),
                "{width}: {:?}",
                window.range
            );
            let drawn = usize::from(window.clipped_left)
                + tabs[window.range.clone()]
                    .iter()
                    .map(Tab::width)
                    .sum::<usize>()
                + usize::from(window.clipped_right);
            assert!(
                drawn <= width.max(tabs[active].width()),
                "{drawn} cells into a {width}-cell bar at {active}"
            );
        }
    }
}

/// Every hidden tab is announced: a window never drops tabs off an end it
/// draws no ellipsis on.
#[test]
fn hidden_tabs_are_always_marked() {
    for active in 0..LABELS.len() {
        let tabs = bar(active, LABELS);
        let total: usize = tabs.iter().map(Tab::width).sum();
        for width in [30usize, 60, 90, total - 1] {
            let window = window(&tabs, width, "…");
            assert_eq!(
                window.clipped_left,
                window.range.start > 0,
                "{width}@{active}"
            );
            assert_eq!(
                window.clipped_right,
                window.range.end < tabs.len(),
                "{width}@{active}"
            );
        }
    }
}
