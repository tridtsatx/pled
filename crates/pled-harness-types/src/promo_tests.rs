use super::*;

/// 22:00-08:00 in UTC+8, as Qwen Cloud states its night discount.
fn night() -> Promo {
    Promo {
        percent: 60,
        from_min: 22 * 60,
        to_min: 8 * 60,
        utc_offset_min: 480,
        note: String::new(),
    }
}

/// Unix seconds of `2026-12-09 <hh>:<mm> UTC`.
fn utc(hh: i64, mm: i64) -> i64 {
    const MIDNIGHT: i64 = 1_796_774_400; // 2026-12-09T00:00:00Z
    MIDNIGHT + hh * 3600 + mm * 60
}

#[test]
fn a_window_over_midnight_is_active_at_both_ends_of_the_night() {
    // 22:00-08:00 UTC+8 = 14:00-00:00 UTC.
    let promo = night();
    assert_eq!(promo.window_secs(), 10 * 3600);
    assert_eq!(
        promo.phase(utc(14, 0)),
        PromoPhase::Active {
            from: utc(14, 0),
            until: utc(24, 0)
        }
    );
    assert!(promo.phase(utc(23, 59)).is_active());
    assert!(
        promo.phase(utc(0, 0) - 1).is_active(),
        "the last second of the night"
    );
}

#[test]
fn the_end_is_exclusive_and_the_start_inclusive() {
    let promo = night();
    // 00:00 UTC = 08:00 UTC+8: over. 13:59 UTC = 21:59 UTC+8: not yet.
    assert_eq!(
        promo.phase(utc(0, 0)),
        PromoPhase::Upcoming {
            from: utc(14, 0),
            until: utc(24, 0)
        }
    );
    assert!(!promo.phase(utc(13, 59)).is_active());
    assert!(promo.phase(utc(14, 0)).is_active());
}

#[test]
fn upcoming_points_at_the_next_window_and_its_boundary() {
    let promo = night();
    let phase = promo.phase(utc(5, 30));
    assert_eq!(
        phase,
        PromoPhase::Upcoming {
            from: utc(14, 0),
            until: utc(24, 0)
        }
    );
    assert_eq!(phase.next_boundary(), utc(14, 0));
    assert_eq!(promo.phase(utc(20, 0)).next_boundary(), utc(24, 0));
}

#[test]
fn a_same_day_window_and_a_negative_zone() {
    // 09:00-17:00 in UTC-5 = 14:00-22:00 UTC.
    let promo = Promo {
        percent: 20,
        from_min: 9 * 60,
        to_min: 17 * 60,
        utc_offset_min: -300,
        note: String::new(),
    };
    assert!(promo.phase(utc(14, 0)).is_active());
    assert!(!promo.phase(utc(22, 0)).is_active());
    assert_eq!(
        promo.phase(utc(23, 0)),
        PromoPhase::Upcoming {
            from: utc(14, 0) + 86_400,
            until: utc(22, 0) + 86_400
        }
    );
}

#[test]
fn invalid_windows_are_refused() {
    let ok = night();
    assert!(ok.is_valid());
    for bad in [
        Promo {
            percent: 0,
            ..night()
        },
        Promo {
            percent: 100,
            ..night()
        },
        Promo {
            from_min: 1440,
            ..night()
        },
        Promo {
            to_min: 22 * 60,
            ..night()
        },
    ] {
        assert!(!bad.is_valid(), "{bad:?}");
    }
}

#[test]
fn it_rides_the_wire_as_an_optional_model_field() {
    let mut info = crate::ModelInfo::default();
    let plain = serde_json::to_value(&info).expect("serialise");
    assert!(plain.get("promo").is_none());
    info.promo = Some(night());
    let json = serde_json::to_string(&info).expect("serialise");
    let back: crate::ModelInfo = serde_json::from_str(&json).expect("parse");
    assert_eq!(back.promo, Some(night()));
    // A catalog cached before the field existed still parses.
    let old: crate::ModelInfo = serde_json::from_value(plain).expect("parse");
    assert_eq!(old.promo, None);
}
