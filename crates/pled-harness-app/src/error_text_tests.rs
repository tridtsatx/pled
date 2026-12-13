use super::*;

#[test]
fn strips_chained_turn_and_request_failed_wrappers() {
    let raw = "turn failed: request failed: request failed (400): Model kimi-k2.7-code isn't included in OpenCode Go";
    let summary = format_error(raw);
    assert_eq!(summary.headline, "turn failed · http 400");
    assert_eq!(summary.status, Some(400));
    assert_eq!(
        summary.detail,
        "Model kimi-k2.7-code isn't included in OpenCode Go"
    );
    assert_eq!(summary.kind, ErrorKind::ModelUnavailable);
}

#[test]
fn classifies_model_unavailable_variants() {
    let cases = [
        (
            "turn failed: request failed (400): Model x isn't included in OpenCode Go",
            Some(400),
        ),
        (
            "turn failed: request failed (400): {\"error\":{\"code\":\"ModelDeprecated\",\"message\":\"This model cannot be used\"}}",
            Some(400),
        ),
        (
            "turn failed: request failed (400): This model has been deprecated",
            Some(400),
        ),
        (
            "turn failed: request failed (400): model is unavailable for this account",
            Some(400),
        ),
        (
            "turn failed: request failed (404): model not found: foo",
            Some(404),
        ),
        (
            "turn failed: request failed (404): The requested model does not exist",
            Some(404),
        ),
    ];

    for (raw, expected_status) in cases {
        let summary = format_error(raw);
        assert_eq!(summary.status, expected_status, "{raw}");
        assert_eq!(summary.kind, ErrorKind::ModelUnavailable, "{raw}");
    }

    // A 404 that is not about a model stays Other.
    let non_model_404 = format_error("turn failed: request failed (404): endpoint not found");
    assert_eq!(non_model_404.status, Some(404));
    assert_eq!(non_model_404.kind, ErrorKind::Other);
}

#[test]
fn stream_refusals_keep_the_provider_detail_under_a_localized_headline() {
    for (prefix, headline) in [
        (
            "blocked by content policy",
            "turn failed · blocked by content policy",
        ),
        (
            "context length exceeded",
            "turn failed · context length exceeded",
        ),
        ("request rejected", "turn failed · request rejected"),
    ] {
        let summary = format_error(&format!("turn failed: request failed: {prefix}: detail"));
        assert_eq!(summary.headline, headline);
        assert_eq!(summary.detail, "detail");
        assert_eq!(summary.kind, ErrorKind::Other);
    }
}

#[test]
fn context_overflow_keeps_the_detail_and_offers_a_way_out() {
    let summary =
        format_error("turn failed: request failed: context length exceeded: too many tokens");
    assert_eq!(summary.detail, "too many tokens");
    assert!(summary.hint.unwrap().contains("larger context"));
    assert!(
        format_error("turn failed: request rejected: bad schema")
            .hint
            .is_none()
    );
}

#[test]
fn classifies_auth_rate_limit_and_network_errors() {
    let auth = format_error("turn failed: authentication failed: 401: invalid key");
    assert_eq!(auth.headline, "turn failed · auth");
    assert_eq!(auth.status, Some(401));
    assert_eq!(auth.kind, ErrorKind::Auth);

    let http_auth = format_error("turn failed: request failed (403): forbidden");
    assert_eq!(http_auth.headline, "turn failed · http 403");
    assert_eq!(http_auth.status, Some(403));
    assert_eq!(http_auth.kind, ErrorKind::Auth);

    let rate = format_error("turn failed: rate limited: slow down");
    assert_eq!(rate.headline, "turn failed · rate limit");
    assert_eq!(rate.kind, ErrorKind::RateLimit);

    let http_rate = format_error("turn failed: request failed (429): too many requests");
    assert_eq!(http_rate.headline, "turn failed · http 429");
    assert_eq!(http_rate.status, Some(429));
    assert_eq!(http_rate.kind, ErrorKind::RateLimit);

    let net = format_error("turn failed: transport: connection reset");
    assert_eq!(net.headline, "turn failed · network");
    assert_eq!(net.kind, ErrorKind::Network);

    let idle = format_error("turn failed: stream idle for 30s");
    assert_eq!(idle.headline, "turn failed · timeout");
    assert_eq!(idle.detail, "for 30s");
    assert_eq!(idle.kind, ErrorKind::Network);

    let no_resp =
        format_error("turn failed: no response from Devin: no response headers within 30s");
    assert_eq!(no_resp.headline, "turn failed · timeout");
    assert_eq!(
        no_resp.detail,
        "no response from Devin: no response headers within 30s"
    );
    assert_eq!(no_resp.kind, ErrorKind::Network);
}

#[test]
fn classifies_region_blocked_distinctly_from_auth_with_proxy_hint() {
    let provider_msg = "turn failed: region blocked: Devin is not available from your network region — set a proxy for this provider in Settings → Providers → Devin → Proxy";
    let direct = format_error(provider_msg);
    assert_eq!(direct.headline, "turn failed · region blocked");
    assert_eq!(direct.kind, ErrorKind::RegionBlocked);
    assert!(
        direct
            .detail
            .contains("Settings → Providers → Devin → Proxy")
    );
    assert_eq!(direct.hint, None, "hint is already in the provider message");

    let raw_403 = format_error(
        r#"turn failed: request failed (403): {"code":"permission_denied","message":"Devin is not available in your region."}"#,
    );
    assert_eq!(raw_403.headline, "turn failed · region blocked");
    assert_eq!(raw_403.status, Some(403));
    assert_eq!(raw_403.kind, ErrorKind::RegionBlocked);
    assert_eq!(raw_403.detail, "Devin is not available in your region.");
    assert!(
        raw_403
            .hint
            .as_deref()
            .is_some_and(|h| h.contains("Settings → Providers"))
    );

    let http_451 = format_error("turn failed: request failed (451): Unavailable For Legal Reasons");
    assert_eq!(http_451.headline, "turn failed · region blocked");
    assert_eq!(http_451.status, Some(451));
    assert_eq!(http_451.kind, ErrorKind::RegionBlocked);
    assert!(http_451.hint.is_some());

    // Legacy logs that previously mislabelled a region block as auth are rescued too.
    let legacy =
        format_error("turn failed: authentication failed: Devin is not available in your region.");
    assert_eq!(legacy.headline, "turn failed · region blocked");
    assert_eq!(legacy.kind, ErrorKind::RegionBlocked);
    assert!(legacy.hint.is_some());

    // Plain 403 without region wording stays Auth.
    let plain_403 = format_error("turn failed: request failed (403): invalid token");
    assert_eq!(plain_403.kind, ErrorKind::Auth);
    assert_eq!(plain_403.hint, None);
}

#[test]
fn strip_prefix_ci_never_slices_mid_char() {
    let text = "bcdefghi\u{FFFD} rest";
    assert_eq!(strip_prefix_ci(text, "turn failed:"), None);
    assert_eq!(strip_prefix_ci("\u{FFFD} x", "turn failed:"), None);
    assert_eq!(
        strip_prefix_ci("Turn Failed: boom", "turn failed:"),
        Some(" boom")
    );
}
