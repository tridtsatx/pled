use pled_harness_types::{RemoteDeviceInfo, RemotePairing, RemoteStatus};

use super::*;

fn device(id: &str, name: &str) -> RemoteDeviceInfo {
    RemoteDeviceInfo {
        id: id.into(),
        name: name.into(),
        public_key: "k".into(),
        paired_at: 1_000,
        last_seen: None,
        connected: false,
    }
}

fn offer() -> RemotePairing {
    RemotePairing {
        relay_url: "wss://r".into(),
        room_id: "r".into(),
        host_key: "k".into(),
        secret: "s".into(),
        expires_at: 1_600,
        code: "pled://pair/1/AAAA".into(),
    }
}

#[test]
fn the_qr_code_needs_its_modules_and_quiet_zone_in_columns() {
    // A version 1 code is 21 modules; 4 modules of quiet zone on both sides.
    assert_eq!(qr_columns(21), 29);
    assert_eq!(qr_fit(21, Some(80)), QrFit::Fits);
    assert_eq!(qr_fit(21, Some(29)), QrFit::Fits);
    assert_eq!(
        qr_fit(21, Some(28)),
        QrFit::TooNarrow { need: 29, have: 28 }
    );
    assert_eq!(qr_fit(21, None), QrFit::NoTerminal);
}

#[test]
fn an_offer_shows_the_qr_on_a_wide_terminal_and_only_the_code_elsewhere() {
    let en = pled_harness_i18n::Localizer::builtin();
    let msg = |key: &str, args: &[(&str, pled_harness_i18n::Arg)]| en.get(key, args).expect(key);
    let wide = offer_text(&offer(), Some(120), 1_000);
    assert!(
        wide.contains('\u{2580}') || wide.contains('\u{2588}'),
        "{wide}"
    );
    assert!(wide.contains("pled://pair/1/AAAA"));
    let expiry = msg("cli-remote-expiry-minutes", &[("count", 10.into())]);
    assert!(
        wide.contains(&msg("cli-remote-offer-valid", &[("expiry", expiry.into())])),
        "{wide}"
    );
    assert!(wide.contains(&msg("cli-remote-offer-waiting", &[])));

    let narrow = offer_text(&offer(), Some(20), 1_000);
    assert!(
        !narrow.contains('\u{2580}') && !narrow.contains('\u{2588}'),
        "{narrow}"
    );
    assert!(narrow.contains("20 columns"), "{narrow}");
    assert!(narrow.contains("pled://pair/1/AAAA"));

    let piped = offer_text(&offer(), None, 1_000);
    assert!(
        !piped.contains("columns"),
        "a pipe is not told about columns: {piped}"
    );
    assert!(!piped.contains('\u{2580}') && !piped.contains('\u{2588}'));
    assert!(
        piped.lines().any(|line| line == "pled://pair/1/AAAA"),
        "the code stands alone on its line: {piped}"
    );
}

#[test]
fn expiry_is_in_minutes_then_seconds() {
    let en = pled_harness_i18n::Localizer::builtin();
    let pick = |key: &str, n: i64| {
        en.get(key, &[("count", pled_harness_i18n::Arg::from(n))])
            .expect(key)
    };
    assert_eq!(
        expiry_text(1_600, 1_000),
        pick("cli-remote-expiry-minutes", 10)
    );
    assert_eq!(
        expiry_text(1_061, 1_000),
        pick("cli-remote-expiry-minutes", 2)
    );
    assert_eq!(
        expiry_text(1_045, 1_000),
        pick("cli-remote-expiry-seconds", 45)
    );
    assert_eq!(
        expiry_text(900, 1_000),
        pick("cli-remote-expiry-seconds", 0)
    );
}

#[test]
fn a_new_device_is_one_the_list_did_not_hold_before() {
    let status = RemoteStatus {
        devices: vec![device("aa", "old"), device("bb", "phone")],
        ..RemoteStatus::default()
    };
    assert_eq!(
        new_device(&["aa".to_owned()], &status).map(|d| d.name.as_str()),
        Some("phone")
    );
    assert!(new_device(&["aa".to_owned(), "bb".to_owned()], &status).is_none());
}

#[test]
fn devices_are_listed_with_age_and_state() {
    let en = pled_harness_i18n::Localizer::builtin();
    let msg = |key: &str, args: &[(&str, pled_harness_i18n::Arg)]| en.get(key, args).expect(key);
    assert!(devices_text(&[], 0).contains(&msg("cli-remote-devices-none", &[])));
    let mut seen = device("0123456789abcdef", "Pixel");
    seen.last_seen = Some(1_000 + 3_600);
    let mut live = device("fedcba9876543210", "Tablet");
    live.connected = true;
    let text = devices_text(
        &[seen, live, device("1111111111111111", "New")],
        1_000 + 7_200,
    );
    assert!(text.contains("Pixel"), "{text}");
    let two_hours = msg("common-ago-hours", &[("count", 2.into())]);
    assert!(text.contains(&two_hours), "{text}");
    let one_hour = msg("common-ago-hours", &[("count", 1.into())]);
    assert!(
        text.contains(&msg(
            "cli-remote-device-last-seen",
            &[("ago", one_hour.into())]
        )),
        "{text}"
    );
    assert!(
        text.contains(&msg("cli-remote-device-connected", &[])),
        "{text}"
    );
    assert!(
        text.contains(&msg("cli-remote-device-never-connected", &[])),
        "{text}"
    );
}

#[test]
fn a_device_is_found_by_id_name_or_id_prefix() {
    let devices = [
        device("0123456789abcdef", "Pixel"),
        device("0123ffffffffffff", "Tablet"),
        device("abcdef0123456789", "pixel"),
    ];
    assert_eq!(
        resolve_device(&devices, "0123456789abcdef").unwrap().name,
        "Pixel"
    );
    assert_eq!(
        resolve_device(&devices, "tablet").unwrap().id,
        "0123ffffffffffff"
    );
    assert_eq!(resolve_device(&devices, "abcd").unwrap().name, "pixel");
    let en = pled_harness_i18n::Localizer::builtin();
    let ambiguous = |query: &str, count: usize, ids: &str| {
        en.get(
            "cli-remote-device-ambiguous",
            &[
                ("query", query.into()),
                ("count", count.into()),
                ("ids", ids.into()),
            ],
        )
        .expect("cli-remote-device-ambiguous")
    };
    // Two devices share the name (ignoring case); two share the id prefix.
    assert_eq!(
        resolve_device(&devices, "PIXEL").unwrap_err().to_string(),
        ambiguous("PIXEL", 2, "0123456789abcdef, abcdef0123456789")
    );
    assert_eq!(
        resolve_device(&devices, "0123").unwrap_err().to_string(),
        ambiguous("0123", 2, "0123456789abcdef, 0123ffffffffffff")
    );
    assert_eq!(
        resolve_device(&devices, "nope").unwrap_err().to_string(),
        en.get("cli-remote-no-device-match", &[("query", "nope".into())])
            .expect("cli-remote-no-device-match")
    );
    assert!(resolve_device(&devices, "  ").is_err());
}
