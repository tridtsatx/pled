use chrono::FixedOffset;

use super::*;

/// 22:00-08:00 UTC+8.
fn night() -> Promo {
    Promo {
        percent: 60,
        from_min: 22 * 60,
        to_min: 8 * 60,
        utc_offset_min: 480,
        note: "Plan promo.".to_string(),
    }
}

/// Unix seconds of 2026-12-09 `h:m` UTC.
fn utc(h: i64, m: i64) -> i64 {
    const MIDNIGHT: i64 = 1_796_774_400; // 2026-12-09T00:00:00Z
    MIDNIGHT + h * 3600 + m * 60
}

fn tz(hours: i32) -> FixedOffset {
    FixedOffset::east_opt(hours * 3600).expect("offset")
}

#[test]
fn in_the_providers_own_zone_it_reads_as_stated() {
    // 05:00 UTC = 13:00 UTC+8: the night has not started.
    let view = view(&night(), utc(5, 0), &tz(8));
    assert!(!view.active);
    assert_eq!(view.row_text, "\u{2212}60% 22\u{2013}08");
    assert_eq!(view.chip_text, None, "the chip only shows an active promo");
    assert_eq!(view.boundary, utc(14, 0), "it starts at 22:00 UTC+8");
}

#[test]
fn the_window_is_converted_to_the_viewers_time() {
    // The same night seen from UTC-5 (Eastern, no DST): 09:00-19:00.
    let view = view(&night(), utc(5, 0), &tz(-5));
    assert_eq!(view.row_text, "\u{2212}60% 09\u{2013}19");
    // And from UTC+5:30, where the edges fall on half hours.
    let india = FixedOffset::east_opt(5 * 3600 + 1800).expect("offset");
    let view = super::view(&night(), utc(5, 0), &india);
    assert_eq!(view.row_text, "\u{2212}60% 19:30\u{2013}05:30");
}

#[test]
fn an_active_window_names_when_it_ends_in_local_time() {
    // 15:00 UTC = 23:00 UTC+8, inside the night; it ends at 08:00 UTC+8 = 00:00 UTC.
    let view = view(&night(), utc(15, 0), &tz(8));
    assert!(view.active);
    assert_eq!(view.chip_text.as_deref(), Some("\u{2212}60% until 08:00"));
    assert_eq!(view.boundary, utc(24, 0));
    let berlin = super::view(&night(), utc(15, 0), &tz(1));
    assert_eq!(berlin.chip_text.as_deref(), Some("\u{2212}60% until 01:00"));
}

#[test]
fn the_tooltip_states_both_zones_and_carries_the_note() {
    let view = view(&night(), utc(5, 0), &tz(1));
    assert_eq!(
        view.tooltip,
        "Plan promo.\n60% off, 15:00\u{2013}01:00 your time every day (22:00\u{2013}08:00 UTC+8 at the provider)."
    );
    let plain = view_without_note();
    assert!(!plain.tooltip.contains('\n'));
}

fn view_without_note() -> PromoView {
    view(
        &Promo {
            note: String::new(),
            ..night()
        },
        utc(5, 0),
        &tz(0),
    )
}

#[test]
fn the_flip_is_exactly_at_the_boundary() {
    let promo = night();
    let before = view(&promo, utc(14, 0) - 1, &tz(0));
    assert!(!before.active);
    assert_eq!(before.boundary, utc(14, 0));
    let at = view(&promo, before.boundary, &tz(0));
    assert!(at.active);
    assert_eq!(at.boundary, utc(24, 0));
    assert!(!view(&promo, at.boundary, &tz(0)).active);
}

#[test]
fn utc_labels() {
    assert_eq!(utc_label(480), "UTC+8");
    assert_eq!(utc_label(-300), "UTC-5");
    assert_eq!(utc_label(330), "UTC+5:30");
    assert_eq!(utc_label(0), "UTC+0");
}
