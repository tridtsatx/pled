use super::*;

#[test]
fn ids_are_64_lowercase_hex_digits() {
    let id = "0123456789abcdef".repeat(4);
    assert!(valid_id(&id));
    assert!(!valid_id(&id.to_uppercase()));
    assert!(!valid_id(&id[1..]));
    assert!(!valid_id("0123456789abcdef"));
    assert!(!valid_id("../../etc/passwd"));
}

#[test]
fn alive_tokens_are_32_lowercase_hex_digits() {
    let token = "0123456789abcdef".repeat(2);
    assert!(valid_alive_token(&token));
    assert!(!valid_alive_token(&token.to_uppercase()));
    assert!(!valid_alive_token(&token[1..]));
    assert!(!valid_alive_token(&"0123456789abcdef".repeat(4)));
    assert!(!valid_alive_token("../../etc/passwd"));
}

#[test]
fn an_alive_body_refuses_unknown_fields() {
    let ok = Alive {
        token: "0123456789abcdef".repeat(2),
    };
    let json = serde_json::to_string(&ok).unwrap();
    assert_eq!(serde_json::from_str::<Alive>(&json).unwrap(), ok);
    let extra = json.replacen('{', "{\"ip\":\"1.2.3.4\",", 1);
    assert!(serde_json::from_str::<Alive>(&extra).is_err());
}

#[test]
fn a_report_round_trips_and_unknown_fields_are_refused() {
    let report = Report {
        schema: SCHEMA,
        period_start: 1,
        period_end: 2,
        models: vec![ModelUse {
            provider: "devin".into(),
            model: "swe-2-1".into(),
            turns: 3,
            failed_turns: 1,
        }],
        ..Report::default()
    };
    let json = serde_json::to_string(&report).unwrap();
    assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    let extra = json.replacen('{', "{\"prompt\":\"secret\",", 1);
    assert!(serde_json::from_str::<Report>(&extra).is_err());
}

#[test]
fn check_enforces_schema_and_caps() {
    let ok = Report {
        schema: SCHEMA,
        ..Report::default()
    };
    assert!(ok.check().is_ok());
    assert!(Report::default().check().is_err());
    let long = Report {
        schema: SCHEMA,
        errors: vec![ErrorCount {
            kind: "x".repeat(MAX_STR + 1),
            count: 1,
        }],
        ..Report::default()
    };
    assert!(long.check().is_err());
}
