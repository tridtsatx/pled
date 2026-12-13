use super::*;

const QWEN_MD: &str = include_str!("../testdata/promo/qwen_token_plan_personal.md");
const ALIYUN_HTML: &str = include_str!("../testdata/promo/aliyun_token_plan_personal.html");

fn ids(parsed: &[(String, Promo)]) -> Vec<&str> {
    parsed.iter().map(|(model, _)| model.as_str()).collect()
}

fn percent(parsed: &[(String, Promo)], model: &str) -> Option<u8> {
    parsed
        .iter()
        .find(|(known, _)| known == model)
        .map(|(_, promo)| promo.percent)
}

#[test]
fn the_qwen_docs_page_gives_both_discount_tiers() {
    let parsed = parse(QWEN_MD, 480);
    assert_eq!(
        ids(&parsed),
        [
            "qwen3.8-max",
            "qwen3.8-flash",
            "deepseek-v4-pro-0813",
            "deepseek-v4-flash-0731",
            "deepseek-v4.1-flash",
            "deepseek-v4.1-flash-1017",
        ]
    );
    assert_eq!(percent(&parsed, "qwen3.8-max"), Some(60));
    assert_eq!(percent(&parsed, "qwen3.8-flash"), Some(60));
    assert_eq!(percent(&parsed, "deepseek-v4.1-flash"), Some(50));
    for (_, promo) in &parsed {
        assert_eq!((promo.from_min, promo.to_min), (22 * 60, 8 * 60));
        assert_eq!(promo.utc_offset_min, 480);
    }
}

#[test]
fn the_china_page_without_a_zone_takes_the_default_one() {
    let parsed = parse(ALIYUN_HTML, 480);
    assert_eq!(parsed.len(), 6, "{parsed:?}");
    assert_eq!(percent(&parsed, "qwen3.8-flash"), Some(60));
    assert_eq!(percent(&parsed, "deepseek-v4-flash-0731"), Some(50));
    assert!(parsed.iter().all(|(_, p)| p.utc_offset_min == 480));
    let elsewhere = parse(ALIYUN_HTML, 0);
    assert!(elsewhere.iter().all(|(_, p)| p.utc_offset_min == 0));
}

#[test]
fn a_zone_the_page_names_beats_the_default() {
    let text = "Between 22:00 and 08:00 (UTC-5), foo-1 enjoy 30% off.";
    let parsed = parse(text, 480);
    assert_eq!(ids(&parsed), ["foo-1"]);
    assert_eq!(parsed[0].1.utc_offset_min, -300);
    assert_eq!(zone("UTC+05:30"), Some(330));
    assert_eq!(zone("UTC+8,"), Some(480));
    assert_eq!(zone("UTC"), None);
    assert_eq!(zone("UTC+99"), None);
}

#[test]
fn markup_and_phrasing_do_not_matter() {
    for text in [
        "<li><strong>Night</strong>: Between 22:00 and 08:00 (UTC+8), <code>a-1</code> and <code>b-2</code> enjoy 40% off.</li>",
        "- **Night**: from 22:00 to 08:00 (UTC+8) `a-1`, `b-2` get 40% off.",
        "Between 22:00-08:00 UTC+8: a-1 and b-2 enjoy 40% Off",
    ] {
        let parsed = parse(text, 0);
        assert_eq!(ids(&parsed), ["a-1", "b-2"], "{text}");
        assert_eq!(percent(&parsed, "a-1"), Some(40), "{text}");
        assert_eq!(parsed[0].1.from_min, 22 * 60, "{text}");
    }
}

#[test]
fn what_is_not_a_window_is_ignored() {
    for text in [
        "",
        "Nothing here.",
        // One time only: a retirement date, not a window.
        "qwen4-max-preview was retired at 10:00 on November 25, 2026 (UTC+8), x-1 enjoy 20% off.",
        // A window with no discount stated.
        "Between 22:00 and 08:00 (UTC+8), a-1 is available.",
        // Discount without models.
        "Between 22:00 and 08:00 (UTC+8) enjoy 60% off.",
        // Nonsense percent and empty span.
        "Between 22:00 and 08:00 (UTC+8), a-1 enjoy 100% off.",
        "Between 22:00 and 22:00 (UTC+8), a-1 enjoy 50% off.",
        "Between 25:00 and 08:00 (UTC+8), a-1 enjoy 50% off.",
    ] {
        assert!(parse(text, 480).is_empty(), "{text}");
    }
}

#[test]
fn the_first_statement_for_a_model_wins_and_the_total_is_bounded() {
    let twice =
        "Between 22:00 and 08:00, a-1 enjoy 60% off. Between 10:00 and 12:00, a-1 enjoy 10% off.";
    let parsed = parse(twice, 0);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].1.percent, 60);

    let many = (0..MAX_PROMOS + 20)
        .map(|n| format!("m-{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let page = format!("Between 22:00 and 08:00, {many} enjoy 10% off.");
    assert_eq!(parse(&page, 0).len(), MAX_PROMOS);
}

#[test]
fn model_ids_are_told_from_prose() {
    for id in ["qwen3.8-max", "deepseek-v4.1-flash-1017", "auto", "o3"] {
        assert!(looks_like_model_id(id), "{id}");
    }
    for word in [
        "Credits",
        "22:00",
        "60%",
        "UTC+8",
        "2026",
        "of",
        "Limited-time",
        "enjoy",
    ] {
        assert!(!looks_like_model_id(word), "{word}");
    }
}
