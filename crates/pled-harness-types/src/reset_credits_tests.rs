use super::*;

fn credit(id: &str, expires_at: Option<i64>) -> ResetCredit {
    ResetCredit {
        id: id.into(),
        expires_at,
    }
}

#[test]
fn the_nearest_expiry_ignores_credits_without_one() {
    let list = ResetCredits {
        provider: "openai".into(),
        supported: true,
        available: 3,
        credits: vec![
            credit("a", Some(300)),
            credit("b", None),
            credit("c", Some(100)),
        ],
    };
    assert_eq!(list.nearest_expiry(), Some(100));
    assert_eq!(ResetCredits::unsupported("x").nearest_expiry(), None);
}

#[test]
fn an_unsupported_list_is_empty_and_round_trips() {
    let list = ResetCredits::unsupported("openrouter");
    assert!(!list.supported);
    assert_eq!(list.available, 0);
    let json = serde_json::to_string(&list).unwrap();
    assert_eq!(serde_json::from_str::<ResetCredits>(&json).unwrap(), list);
}

#[test]
fn a_redeem_reply_skips_a_missing_list() {
    let reply = ResetRedeemed {
        provider: "openai".into(),
        ok: false,
        code: RESET_CODE_NOTHING_TO_RESET.into(),
        credits: None,
    };
    let json = serde_json::to_string(&reply).unwrap();
    assert!(!json.contains("credits"));
    assert_eq!(serde_json::from_str::<ResetRedeemed>(&json).unwrap(), reply);
}
