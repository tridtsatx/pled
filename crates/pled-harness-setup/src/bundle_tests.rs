use super::*;

const KEY: &str = "sk-live-0123456789abcdef";

fn sample() -> Bundle {
    Bundle {
        version: SCHEMA_VERSION,
        providers: vec![ProviderKey {
            id: "opencode-go".into(),
            api_key: KEY.into(),
            extra: None,
        }],
        defaults: Some(Defaults {
            model: Some("opencode-go/kimi-k2.5".into()),
            effort: Some(Effort::High),
        }),
        models: None,
        ui: Some(UiPrefs {
            theme: Some("graphite".into()),
            show_thinking: Some(true),
            beginner_mode: None,
        }),
    }
}

fn invalid_message(text: &str) -> String {
    match Bundle::parse(text) {
        Err(SetupError::Invalid(message)) => message,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn round_trips_through_the_file_text() {
    let bundle = sample();
    let text = bundle.to_toml().unwrap();
    assert!(text.starts_with("# pled setup file. It contains live API keys"));
    assert_eq!(Bundle::parse(&text).unwrap(), bundle);
}

#[test]
fn parses_the_documented_example() {
    let text = r#"
version = 1

[[providers]]
id = "opencode-go"
api_key = "sk-live-0123456789abcdef"

[defaults]
model = "opencode-go/kimi-k2.5"
effort = "high"

[ui]
theme = "graphite"
show_thinking = true
"#;
    assert_eq!(Bundle::parse(text).unwrap(), sample());
}

#[test]
fn legacy_setup_preserves_desktop_choices_without_reexporting_retired_keys() {
    let bundle = Bundle::parse(
        "version = 1\n[ui]\ntheme = 'pled-light'\nvim = true\nshow_thinking = false\n",
    )
    .unwrap();
    let ui = bundle.ui.as_ref().unwrap();
    assert_eq!(ui.theme.as_deref(), Some("pled-light"));
    assert_eq!(ui.show_thinking, Some(false));
    assert!(!bundle.to_toml().unwrap().contains("vim"));
    let retired = Bundle::parse("version = 1\n[ui]\ntheme = 'nord'\nshow_thinking = true\n")
        .unwrap()
        .ui
        .unwrap();
    assert_eq!(retired.theme, None);
    assert_eq!(retired.show_thinking, Some(true));
    assert!(Bundle::parse("version = 1\n[ui]\nvim = 'bad'\nshow_thinking = true\n").is_err());
}

#[test]
fn unknown_keys_are_errors_at_every_level() {
    let top = invalid_message("version = 1\nhooks = []\n[defaults]\neffort = \"low\"\n");
    assert!(top.contains("hooks"), "{top}");
    let nested = invalid_message("version = 1\n[ui]\ntheme = \"graphite\"\ncommand = \"rm\"\n");
    assert!(nested.contains("command"), "{nested}");
    let mcp = invalid_message(
        "version = 1\n[[providers]]\nid = \"zai\"\napi_key = \"k-123456789012\"\nbase_url = \"x\"\n",
    );
    assert!(mcp.contains("base_url"), "{mcp}");
}

#[test]
fn version_is_checked_before_the_schema() {
    assert!(matches!(
        Bundle::parse("version = 2\nnew_section = 1\n"),
        Err(SetupError::Version { found: 2 })
    ));
    assert!(invalid_message("[defaults]\neffort = \"low\"\n").contains("version = 1"));
    assert!(invalid_message("version = \"1\"\n").contains("version = 1"));
}

#[test]
fn only_known_api_key_providers_and_canonical_ids() {
    let with_provider =
        |id: &str| format!("version = 1\n[[providers]]\nid = \"{id}\"\napi_key = \"{KEY}\"\n");
    for refused in ["openai", "claude-sub", "ollama", "custom", "nope"] {
        let message = invalid_message(&with_provider(refused));
        assert!(
            message.contains("cannot be shared in a setup file"),
            "{refused}: {message}"
        );
    }
    let devin = Bundle::parse(&with_provider("devin")).unwrap();
    assert_eq!(devin.providers[0].id, "devin");

    let bundle = Bundle::parse(&with_provider("OpenCodeGo")).unwrap();
    assert_eq!(bundle.providers[0].id, "opencode-go");

    let twice = format!(
        "{}[[providers]]\nid = \"opencodego\"\napi_key = \"{KEY}\"\n",
        with_provider("opencode-go")
    );
    assert!(invalid_message(&twice).contains("listed twice"));
}

#[test]
fn hostile_values_are_refused_without_echoing_them() {
    let escape =
        "version = 1\n[[providers]]\nid = \"zai\\u001b[2J\"\napi_key = \"k-123456789012\"\n";
    let message = invalid_message(escape);
    assert!(!message.contains('\u{1b}'), "{message:?}");

    let spaced = "version = 1\n[[providers]]\nid = \"zai\"\napi_key = \"sk-secret with-space\"\n";
    let message = invalid_message(spaced);
    assert!(message.contains("API key for 'zai'"), "{message}");
    assert!(!message.contains("sk-secret"), "{message}");

    let padded = "version = 1\n[[providers]]\nid = \"zai\"\napi_key = \"  k-123456789012\\n\"\n";
    assert_eq!(
        Bundle::parse(padded).unwrap().providers[0].api_key,
        "k-123456789012"
    );
}

#[test]
fn default_model_needs_a_catalog_provider_prefix() {
    let with_model = |model: &str| format!("version = 1\n[defaults]\nmodel = \"{model}\"\n");
    assert!(invalid_message(&with_model("kimi-k2.5")).contains("provider/model"));
    assert!(invalid_message(&with_model("bubna/gemini")).contains("unknown provider 'bubna'"));
    assert!(invalid_message(&with_model("kimi/k2")).contains("write the provider as 'moonshot'"));
    assert!(invalid_message(&with_model("zai/glm 5")).contains("contains spaces"));
    // OAuth providers are fine as a default route: the receiver may sign in.
    Bundle::parse(&with_model("openai/gpt-5.5")).unwrap();
    assert!(matches!(
        Bundle::parse("version = 1\n[defaults]\neffort = \"extreme\"\n"),
        Err(SetupError::Invalid(_))
    ));
}

#[test]
fn theme_must_be_built_in() {
    assert!(
        invalid_message("version = 1\n[ui]\ntheme = \"my-own\"\n").contains("not a built-in theme")
    );
    Bundle::parse("version = 1\n[ui]\ntheme = \"pled-light\"\n").unwrap();
}

#[test]
fn an_empty_or_oversized_file_is_refused() {
    assert!(invalid_message("version = 1\n").contains("sets nothing"));
    assert!(invalid_message("version = 1\n[ui]\n").contains("sets nothing"));
    let huge = format!("version = 1\n# {}\n", "x".repeat(MAX_BUNDLE_BYTES));
    assert!(matches!(
        Bundle::parse(&huge),
        Err(SetupError::TooLarge { .. })
    ));
}

#[test]
fn a_parse_error_does_not_quote_the_source_line() {
    let broken = format!("version = 1\n[[providers]]\nid = \"zai\"\napi_key = \"{KEY}\" junk\n");
    let message = invalid_message(&broken);
    assert!(!message.contains(KEY), "{message}");
}

#[test]
fn masking_keeps_a_vendor_prefix_and_the_tail_only() {
    assert_eq!(mask_key(KEY), "sk-…cdef");
    assert_eq!(mask_key("sk_abcdefghijklmnop"), "sk_…mnop");
    assert_eq!(mask_key("AIzaSyD0123456789xyz"), "…9xyz");
    // a digit before the dash is not a vendor prefix
    assert_eq!(mask_key("a1-bcdefghijklmnop"), "…mnop");
    assert_eq!(mask_key("short-key"), "…");
    assert_eq!(mask_key(""), "…");
    let debug = format!("{:?}", sample());
    assert!(!debug.contains(KEY), "{debug}");
    assert!(debug.contains("sk-…cdef"), "{debug}");
}

#[test]
fn summary_lists_every_change_with_masked_keys() {
    let summary = render_summary(&sample(), Some("openai/gpt-5.5"));
    assert!(!summary.contains(KEY), "{summary}");
    for expected in [
        "OpenCode Go (opencode-go)  sk-…cdef",
        "default model   opencode-go/kimi-k2.5  (replaces openai/gpt-5.5)",
        "default effort  high",
        "theme           graphite",
        "show thinking   on",
    ] {
        assert!(
            summary.contains(expected),
            "missing {expected:?} in\n{summary}"
        );
    }
    let same = render_summary(&sample(), Some("opencode-go/kimi-k2.5"));
    assert!(!same.contains("replaces"), "{same}");
}

#[test]
fn round_trips_devin_entry_with_extras_and_models_allowlist() {
    let token = "devin-session-token$0123456789abcdef";
    let bundle = Bundle {
        version: SCHEMA_VERSION,
        providers: vec![ProviderKey {
            id: "devin".into(),
            api_key: token.into(),
            extra: Some(ProviderExtra {
                api_server_url: Some("https://server.codeium.com".into()),
                devin_webapp_host: Some("https://app.devin.ai".into()),
                devin_api_url: Some("https://api.devin.ai".into()),
            }),
        }],
        defaults: Some(Defaults {
            model: Some("devin/swe-2-1".into()),
            effort: None,
        }),
        models: Some(ModelsPolicy {
            allowed: vec!["devin/swe-2-1".into()],
        }),
        ui: None,
    };
    let text = bundle.to_toml().unwrap();
    let parsed = Bundle::parse(&text).unwrap();
    assert_eq!(parsed, bundle);

    let summary = render_summary_with_context(&parsed, None, &["opencode-go/*".to_owned()]);
    assert!(!summary.contains(token), "{summary}");
    assert!(summary.contains("Devin (devin)  devin-…cdef"), "{summary}");
    assert!(
        summary.contains("allowed models  devin/swe-2-1  (replaces opencode-go/*)"),
        "{summary}"
    );
}

#[test]
fn devin_extra_and_models_allowlist_are_strictly_validated() {
    let non_devin_extra = r#"
version = 1
[[providers]]
id = "zai"
api_key = "k-123456789012"
[providers.extra]
api_server_url = "https://server.codeium.com"
"#;
    assert!(invalid_message(non_devin_extra).contains("only allowed for 'devin'"));

    let http_extra = r#"
version = 1
[[providers]]
id = "devin"
api_key = "devin-session-token$0123456789"
[providers.extra]
api_server_url = "http://server.codeium.com"
"#;
    assert!(invalid_message(http_extra).contains("https://"));

    let unknown_extra = r#"
version = 1
[[providers]]
id = "devin"
api_key = "devin-session-token$0123456789"
[providers.extra]
bogus = "https://example.com"
"#;
    assert!(invalid_message(unknown_extra).contains("bogus"));

    // Wildcards and exact entries work in `[models] allowed`; bad ones fail.
    Bundle::parse("version = 1\n[models]\nallowed = [\"devin/*\", \"opencode-go/kimi-k2.5\"]\n")
        .unwrap();
    assert!(
        invalid_message("version = 1\n[models]\nallowed = [\"devin/swe-*\"]\n")
            .contains("whole-provider wildcard")
    );
    assert!(
        invalid_message("version = 1\n[models]\nallowed = [\"kimi/k2\"]\n")
            .contains("write the provider as 'moonshot'")
    );
    assert!(
        invalid_message("version = 1\n[models]\nallowed = [\"nope/m\"]\n")
            .contains("unknown provider 'nope'")
    );

    // Default model contradicting `[models].allowed` is caught immediately.
    let mismatch = r#"
version = 1
[defaults]
model = "opencode-go/kimi-k2.5"
[models]
allowed = ["devin/swe-2-1"]
"#;
    assert!(invalid_message(mismatch).contains("not included in [models].allowed"));
}

#[test]
fn detects_setup_files_by_header_or_encryption_regardless_of_name() {
    let dir = tempfile::tempdir().unwrap();

    let plain = dir.path().join("for_friend.toml");
    let text = sample().to_toml().unwrap();
    std::fs::write(&plain, &text).unwrap();
    assert!(is_setup_file_candidate(&plain));
    assert_eq!(
        detect_setup_file(&plain).unwrap(),
        Some(DetectedSetup::Plain(sample()))
    );

    let russian = dir.path().join("my-config.toml");
    std::fs::write(
        &russian,
        "\u{feff}# сетап для пледа\nversion = 1\n[ui]\nbeginner_mode = true\n",
    )
    .unwrap();
    assert!(is_setup_file_candidate(&russian));
    match detect_setup_file(&russian).unwrap() {
        Some(DetectedSetup::Plain(bundle)) => {
            assert_eq!(bundle.ui.and_then(|u| u.beginner_mode), Some(true));
        }
        other => panic!("expected Plain bundle, got {other:?}"),
    }

    let encrypted = dir.path().join("secret.toml");
    let armored = crate::crypto::encrypt(&text, "correct-horse-battery").unwrap();
    std::fs::write(&encrypted, format!("# pled setup encrypted\n{armored}")).unwrap();
    assert!(is_setup_file_candidate(&encrypted));
    match detect_setup_file(&encrypted).unwrap() {
        Some(DetectedSetup::Encrypted(body)) => {
            assert!(crate::crypto::is_encrypted(&body));
            let dec = crate::crypto::decrypt(&body, "correct-horse-battery").unwrap();
            assert_eq!(Bundle::parse(&dec).unwrap(), sample());
        }
        other => panic!("expected Encrypted, got {other:?}"),
    }

    let cargo = dir.path().join("Cargo.toml");
    std::fs::write(&cargo, "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
    assert!(!is_setup_file_candidate(&cargo));
    assert_eq!(detect_setup_file(&cargo).unwrap(), None);

    let broken = dir.path().join("broken_setup.toml");
    std::fs::write(&broken, "# pled setup file\nversion = 1\nbad_key = true\n").unwrap();
    assert!(is_setup_file_candidate(&broken));
    assert!(matches!(
        detect_setup_file(&broken),
        Err(SetupError::Invalid(_))
    ));
}
