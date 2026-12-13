use super::*;

fn sample(provider: &str, identity: Identity, plain_ms: u32, encrypted_ms: u32) -> Sample {
    Sample {
        id: format!("{provider}/plain"),
        provider: provider.to_string(),
        name: provider.to_string(),
        identity,
        plain_ms,
        encrypted_ms: Some(encrypted_ms),
    }
}

fn text(value: &str) -> Identity {
    Identity::Text(value.to_string())
}

#[test]
fn documented_identity_formats() {
    for ok in ["fra", "FRA", "fra12", "iad1"] {
        assert!(is_cloudflare_identity(ok), "{ok}");
    }
    for bad in ["", "fr", "fra1234", "res722.fra", "dnsmasq-2.90", "12fra"] {
        assert!(!is_cloudflare_identity(bad), "{bad}");
    }
    for ok in ["res722.fra", "res300.ams.rrdns.pch.net", "RES1.IAD"] {
        assert!(is_quad9_identity(ok), "{ok}");
    }
    for bad in [
        "fra12",
        "res.fra",
        "resx.fra",
        "res722",
        "res722.frankfurt",
        "dnsmasq",
    ] {
        assert!(!is_quad9_identity(bad), "{bad}");
    }
}

#[test]
fn same_identity_under_different_providers_is_intercepted() {
    let flagged = classify(&[
        sample("cloudflare", text("router"), 1, 144),
        sample("google", text("Router"), 1, 200),
        sample("quad9", text("res722.fra"), 1, 311),
    ]);
    assert!(flagged.contains_key("cloudflare/plain"));
    assert!(flagged.contains_key("google/plain"));
    assert!(
        !flagged.contains_key("quad9/plain"),
        "a documented identity proves itself"
    );
    assert!(flagged["google/plain"].contains("cloudflare"));
}

#[test]
fn distinct_documented_identities_are_kept_whatever_the_timing() {
    let flagged = classify(&[
        sample("cloudflare", text("fra12"), 1, 144),
        sample("quad9", text("res722.fra"), 1, 311),
    ]);
    assert!(flagged.is_empty(), "{flagged:?}");
}

#[test]
fn the_same_provider_twice_is_not_a_duplicate() {
    let mut second = sample("cloudflare", text("fra12"), 1, 144);
    second.id = "cloudflare/plain#2".to_string();
    let flagged = classify(&[sample("cloudflare", text("fra12"), 1, 144), second]);
    assert!(flagged.is_empty());
}

#[test]
fn identity_in_the_wrong_format_is_intercepted_and_taints_the_unverified() {
    let flagged = classify(&[
        sample("quad9", text("fra12"), 5, 100),
        sample("cloudflare", text("fra12"), 7, 100),
        sample("google", Identity::Unsupported, 9, 100),
    ]);
    // quad9 answered a Cloudflare-shaped identity; cloudflare shares it.
    assert_eq!(flagged.len(), 3, "{flagged:?}");
    assert!(flagged["google/plain"].contains("intercepted"));
}

#[test]
fn unsupported_probe_uses_the_timing_signal() {
    let lockstep = [
        sample("cloudflare", Identity::Unsupported, 65, 144),
        sample("google", Identity::NoAnswer, 65, 200),
        sample("adguard", Identity::Unsupported, 66, 311),
    ];
    let flagged = classify(&lockstep);
    assert_eq!(flagged.len(), 3);
    assert!(flagged["google/plain"].contains("65–66 ms"));

    // Spread too wide for one box, or encrypted endpoints that are alike: kept.
    let mut spread = lockstep.to_vec();
    spread[2].plain_ms = 90;
    assert!(classify(&spread).is_empty());
    let mut alike = lockstep.to_vec();
    for s in &mut alike {
        s.encrypted_ms = Some(60);
    }
    assert!(classify(&alike).is_empty());
}

#[test]
fn timing_needs_two_providers_with_encrypted_counterparts() {
    assert!(classify(&[sample("cloudflare", Identity::Unsupported, 1, 144)]).is_empty());
    let mut one_encrypted = [
        sample("cloudflare", Identity::Unsupported, 1, 144),
        sample("google", Identity::Unsupported, 1, 400),
    ];
    one_encrypted[1].encrypted_ms = None;
    assert!(classify(&one_encrypted).is_empty());
}

#[test]
fn a_verified_resolver_is_left_out_of_the_timing_group() {
    // Cloudflare proves itself; the remaining two lockstep ones are flagged
    // only when they stand alone as a group of two providers.
    let flagged = classify(&[
        sample("cloudflare", text("fra12"), 1, 144),
        sample("google", Identity::Unsupported, 1, 250),
        sample("adguard", Identity::Unsupported, 1, 311),
    ]);
    assert!(!flagged.contains_key("cloudflare/plain"));
    assert!(flagged.contains_key("google/plain"));
    assert!(flagged.contains_key("adguard/plain"));
}
