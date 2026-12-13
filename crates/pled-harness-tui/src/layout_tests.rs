use ratatui::layout::Rect;

use crate::layout::{RailDemand, WidthTier, compute, compute_rail};

#[test]
fn test_width_tiers() {
    assert_eq!(WidthTier::for_width(60), WidthTier::Tiny);
    assert_eq!(WidthTier::for_width(79), WidthTier::Tiny);
    assert_eq!(WidthTier::for_width(80), WidthTier::Narrow);
    assert_eq!(WidthTier::for_width(99), WidthTier::Narrow);
    assert_eq!(WidthTier::for_width(100), WidthTier::Normal);
    assert_eq!(WidthTier::for_width(129), WidthTier::Normal);
    assert_eq!(WidthTier::for_width(130), WidthTier::Wide);
    assert_eq!(WidthTier::for_width(200), WidthTier::Wide);

    assert_eq!(WidthTier::Tiny.rail_width(), 0);
    assert_eq!(WidthTier::Narrow.rail_width(), 28);
    assert_eq!(WidthTier::Normal.rail_width(), 31);
    assert_eq!(WidthTier::Wide.rail_width(), 31);
}

#[test]
fn test_layout_wide_no_panel() {
    let area = Rect::new(0, 0, 140, 40);
    let layout = compute(area, 1, false, 0, 0);

    assert_eq!(layout.tier, WidthTier::Wide);
    assert_eq!(layout.rail.width, 31);
    assert_eq!(layout.rail_separator.width, 1);
    // left column = 140 - 31 - 2 = 107 (one blank column before the separator)
    assert_eq!(layout.dialog.width, 107);
    assert!(layout.panel.is_none());
    assert!(layout.panel_separator.is_none());
    assert_eq!(layout.footer.height, 2);
    assert_eq!(layout.input_bottom.height, 1);
    assert_eq!(layout.input.height, 1);
    assert_eq!(layout.input_top.height, 1);
    assert_eq!(layout.dialog.height, 40 - 2 - 1 - 1 - 1);
}

#[test]
fn test_layout_wide_with_panel() {
    let area = Rect::new(0, 0, 140, 40);
    let layout = compute(area, 1, true, 0, 0);

    assert_eq!(layout.tier, WidthTier::Wide);
    assert!(layout.panel.is_some());
    assert!(layout.panel_separator.is_some());
    let left_w = 140 - 31 - 2; // 107 (one blank column before the separator)
    let avail_w = left_w - 1; // 106
    let dialog_w = avail_w * 50 / 100; // 53
    let panel_w = avail_w - dialog_w; // 53
    assert_eq!(layout.dialog.width, dialog_w);
    assert_eq!(layout.panel.unwrap().width, panel_w);
    assert_eq!(layout.panel_separator.unwrap().width, 1);
}

#[test]
fn test_layout_tiny() {
    let area = Rect::new(0, 0, 60, 20);
    let layout = compute(area, 1, false, 0, 0);

    assert_eq!(layout.tier, WidthTier::Tiny);
    assert_eq!(layout.rail.width, 0);
    assert_eq!(layout.rail_separator.width, 0);
    assert_eq!(layout.dialog.width, 60);
}

#[test]
fn test_preview_strip_sits_directly_above_the_prompt_frame() {
    let area = Rect::new(0, 0, 140, 40);
    let layout = compute(area, 1, false, 6, 0);

    // Strip borrows rows from the dialog; input/footer geometry is unchanged.
    assert_eq!(layout.preview.height, 6);
    assert_eq!(layout.preview.bottom(), layout.input_top.y);
    assert_eq!(layout.input_top.bottom(), layout.input.y);
    assert_eq!(layout.preview.width, layout.input_top.width);
    assert_eq!(layout.input.height, 1);
    assert_eq!(layout.footer.height, 2);
    assert_eq!(layout.dialog.height, 40 - 2 - 1 - 1 - 1 - 6);

    // Zero lines -> zero-height strip, layout identical to no-strip.
    let layout_zero = compute(area, 1, false, 0, 0);
    assert_eq!(layout_zero.preview.height, 0);
    assert_eq!(layout_zero.dialog.height, 40 - 2 - 1 - 1 - 1);

    // A strip taller than the space above the input is clamped; the input
    // itself never shrinks.
    let tiny = Rect::new(0, 0, 140, 10);
    let layout_tiny = compute(tiny, 1, false, 6, 0);
    assert_eq!(layout_tiny.preview.bottom(), layout_tiny.input_top.y);
    assert!(layout_tiny.preview.height < 10 - 2 - 1);
    assert_eq!(layout_tiny.input.height, 1);
}

/// `mockMain` at 120 columns: the dialog is 87 wide, the separator sits in
/// column 88 and the rail's zones run from column 90 to 118.
#[test]
fn the_main_screen_at_120_columns_matches_the_mockup() {
    let layout = compute(Rect::new(0, 0, 120, 39), 1, false, 0, 0);
    assert_eq!(layout.dialog.width, 87);
    assert_eq!(layout.rail_separator.x, 88);
    let rail = compute_rail(
        layout.rail,
        RailDemand {
            plan_lines: 6,
            agent_lines: 5,
            background_lines: 2,
            session_lines: 5,
            agent_select_mode: false,
        },
    );
    assert_eq!((rail.plan.x, rail.plan.right()), (90, 119));
    // PLAN 0-5, AGENTS 7-11, BACKGROUND 13-14, SESSION 16-20.
    assert_eq!((rail.plan.y, rail.plan.height), (0, 6));
    assert_eq!((rail.agents.y, rail.agents.height), (7, 5));
    assert_eq!((rail.background.y, rail.background.height), (13, 2));
    assert_eq!((rail.session.y, rail.session.height), (16, 5));
}

#[test]
fn rail_zones_that_show_nothing_take_no_gap() {
    let rail = compute_rail(
        Rect::new(100, 0, 31, 34),
        RailDemand {
            plan_lines: 0,
            agent_lines: 0,
            background_lines: 3,
            session_lines: 5,
            agent_select_mode: false,
        },
    );
    assert_eq!(rail.plan.height, 0);
    assert_eq!(rail.agents.height, 0);
    assert_eq!((rail.background.y, rail.background.height), (0, 3));
    assert_eq!((rail.session.y, rail.session.height), (4, 5));
}

#[test]
fn the_select_mode_rail_gives_the_agents_every_spare_row() {
    let rail = compute_rail(
        Rect::new(100, 0, 31, 34),
        RailDemand {
            plan_lines: 5,
            agent_lines: 3,
            background_lines: 0,
            session_lines: 5,
            agent_select_mode: true,
        },
    );
    assert_eq!(rail.plan.height, 1);
    // 34 rows - plan (1 + gap) - session (5 + gap) = 26.
    assert_eq!((rail.agents.y, rail.agents.height), (2, 26));
    assert_eq!((rail.session.y, rail.session.height), (29, 5));
}

#[test]
fn a_short_rail_counts_the_agents_and_cuts_the_bottom() {
    let rail = compute_rail(
        Rect::new(100, 0, 31, 10),
        RailDemand {
            plan_lines: 4,
            agent_lines: 9,
            background_lines: 2,
            session_lines: 5,
            agent_select_mode: false,
        },
    );
    assert_eq!(rail.plan.height, 4);
    // No room to list them: the one line that counts them.
    assert_eq!((rail.agents.y, rail.agents.height), (5, 1));
    assert_eq!((rail.background.y, rail.background.height), (7, 2));
    assert_eq!(rail.session.height, 0);
}

#[test]
fn test_toast_strip_borrows_rows_above_input_separator() {
    let area = Rect::new(0, 0, 140, 40);

    // No toasts: zero-height strip, the dialog keeps every row.
    let layout = compute(area, 1, false, 0, 0);
    assert_eq!(layout.toast.height, 0);
    assert_eq!(layout.dialog.height, 40 - 2 - 1 - 1 - 1);

    // Two toasts: a 2-row strip directly above the input separator,
    // spanning the full left column, its rows borrowed from the dialog.
    let layout = compute(area, 1, false, 0, 2);
    assert_eq!(layout.toast.height, 2);
    assert_eq!(layout.toast.bottom(), layout.input_top.y);
    assert_eq!(layout.toast.x, layout.dialog.x);
    assert_eq!(layout.toast.width, 107);
    assert_eq!(layout.dialog.bottom(), layout.toast.y);
    assert_eq!(layout.dialog.height, 40 - 2 - 1 - 1 - 1 - 2);

    // The strip is capped at TOAST_STRIP_MAX rows no matter what is asked.
    let capped = compute(area, 1, false, 0, 9);
    assert_eq!(capped.toast.height, crate::layout::TOAST_STRIP_MAX);

    // Panel open: the strip still spans the full column — the panel bottom
    // shrinks with the dialog, so the strip's rows are free across it.
    let layout_panel = compute(area, 1, true, 0, 1);
    assert_eq!(layout_panel.toast.height, 1);
    assert_eq!(layout_panel.toast.bottom(), layout_panel.input_top.y);
    assert_eq!(layout_panel.dialog.bottom(), layout_panel.toast.y);
    assert_eq!(layout_panel.panel.unwrap().bottom(), layout_panel.toast.y);
}

/// The prompt is two full-width rules around full-width text rows: at every
/// size the rules, the input and the footer stack without overlap, the text
/// takes the whole left column, and nothing runs past the screen.
#[test]
fn the_prompt_rules_fit_at_every_size() {
    for (w, h) in [(8, 10), (11, 10), (60, 20), (80, 24), (120, 34), (200, 60)] {
        for lines in [1, 3, 6] {
            for (preview, toast) in [(0, 0), (4, 2)] {
                let l = compute(Rect::new(0, 0, w, h), lines, false, preview, toast);
                let ctx = format!("{w}x{h} lines={lines} preview={preview}");
                assert_eq!(l.input_top.height, 1, "{ctx}");
                assert_eq!(l.input_bottom.height, 1, "{ctx}");
                for rect in [l.input_top, l.input, l.input_bottom] {
                    assert_eq!(rect.x, l.footer.x, "{ctx}");
                    assert_eq!(rect.width, l.footer.width, "{ctx}");
                }
                assert_eq!(l.input_top.bottom(), l.input.y, "{ctx}");
                assert_eq!(l.input.bottom(), l.input_bottom.y, "{ctx}");
                assert_eq!(l.input_bottom.bottom(), l.footer.y, "{ctx}");
                assert_eq!(l.footer.bottom(), h, "{ctx}");
                assert_eq!(l.preview.bottom(), l.input_top.y, "{ctx}");
                assert_eq!(l.toast.bottom(), l.preview.y, "{ctx}");
                assert_eq!(l.dialog.bottom(), l.toast.y, "{ctx}");
                assert!(l.input.height >= 1, "{ctx}");
            }
        }
    }
    // Too short for the top rule: the text still keeps the whole column.
    let short = compute(Rect::new(0, 0, 80, 3), 1, false, 0, 0);
    assert_eq!(short.input_top.height, 0);
    assert_eq!(short.input.x, short.input_bottom.x);
    assert_eq!(short.input.width, short.input_bottom.width);
}
