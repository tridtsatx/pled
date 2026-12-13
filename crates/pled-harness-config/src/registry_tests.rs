use std::path::PathBuf;

use pled_harness_types::Config;
use pled_harness_types::model::Effort;

use super::*;

fn walk_leaf_keys(prefix: &str, value: &toml::Value, out: &mut Vec<String>) {
    match value {
        toml::Value::Table(table) => {
            if table.is_empty() {
                if !prefix.is_empty()
                    && !SETTINGS
                        .iter()
                        .any(|e| e.dotted_key.starts_with(&format!("{prefix}.")))
                {
                    out.push(prefix.to_string());
                }
            } else {
                for (k, v) in table {
                    let next = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    walk_leaf_keys(&next, v, out);
                }
            }
        }
        toml::Value::Array(_)
        | toml::Value::String(_)
        | toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_) => {
            if !prefix.is_empty() {
                out.push(prefix.to_string());
            }
        }
    }
}

#[test]
fn test_drift_guard_default_config() {
    let cfg = Config::default();
    let toml_val = toml::Value::try_from(&cfg).expect("Config::default should serialize to toml");

    let mut leaf_keys = Vec::new();
    walk_leaf_keys("", &toml_val, &mut leaf_keys);
    assert!(!leaf_keys.is_empty(), "Leaf keys must not be empty");

    for key in &leaf_keys {
        let in_registry = find_entry(key).is_some();
        let in_skip_list = SKIP_LIST.contains(&key.as_str());
        assert!(
            in_registry || in_skip_list,
            "Drift guard failure: leaf key '{key}' from Config::default() is neither in the registry nor on the SKIP_LIST"
        );
    }
}

#[test]
fn test_drift_guard_fully_populated_config() {
    let mut cfg = Config::default();
    // Populate all Option fields to Some(...) so serde outputs their keys
    cfg.provider.default = Some("test/model".to_string());
    cfg.daemon.socket = Some(PathBuf::from("/tmp/pled.sock"));
    cfg.context.compaction_model = Some("test/compact".to_string());
    cfg.session.title_model = Some("test/title".to_string());
    cfg.permissions.explain_model = Some("test/explain".to_string());
    cfg.font.family = Some("JetBrains Mono".to_string());
    cfg.font.size = Some(14);
    cfg.font.weight = Some("bold".to_string());

    let toml_val = toml::Value::try_from(&cfg).expect("populated Config should serialize to toml");

    let mut leaf_keys = Vec::new();
    walk_leaf_keys("", &toml_val, &mut leaf_keys);

    for key in &leaf_keys {
        let in_registry = find_entry(key).is_some();
        let in_skip_list = SKIP_LIST.contains(&key.as_str());
        assert!(
            in_registry || in_skip_list,
            "Drift guard failure: populated leaf key '{key}' is neither in the registry nor on the SKIP_LIST"
        );
    }
}

#[test]
fn test_value_read_back_for_each_kind() {
    let mut cfg = Config::default();
    cfg.ui.mouse = true;
    cfg.exec.yield_after_secs = 25;
    cfg.context.compaction_threshold = Some(0.75);
    cfg.ui.color = "truecolor".to_string();
    cfg.provider.effort = Some(Effort::High);

    // Bool
    assert_eq!(read_value(&cfg, "ui.mouse"), Some("true".to_string()));
    // Integer
    assert_eq!(
        read_value(&cfg, "exec.yield_after_secs"),
        Some("25".to_string())
    );
    // Float
    assert_eq!(
        read_value(&cfg, "context.compaction_threshold"),
        Some("0.75".to_string())
    );
    // Enum
    assert_eq!(read_value(&cfg, "ui.color"), Some("truecolor".to_string()));
    assert_eq!(
        read_value(&cfg, "provider.effort"),
        Some("high".to_string())
    );
    // Action
    assert!(
        read_value(&cfg, "keys")
            .unwrap()
            .contains("custom bindings (/keys)")
    );
}

#[test]
fn test_validation_accepts_good_values() {
    let bool_entry = find_entry("ui.mouse").unwrap();
    assert_eq!(
        validate_candidate(bool_entry, "true").unwrap(),
        toml::Value::Boolean(true)
    );
    assert_eq!(
        validate_candidate(bool_entry, "false").unwrap(),
        toml::Value::Boolean(false)
    );

    let int_entry = find_entry("exec.yield_after_secs").unwrap();
    assert_eq!(
        validate_candidate(int_entry, "30").unwrap(),
        toml::Value::Integer(30)
    );

    let float_entry = find_entry("context.compaction_threshold").unwrap();
    assert_eq!(
        validate_candidate(float_entry, "0.80").unwrap(),
        toml::Value::Float(0.80)
    );

    let enum_entry = find_entry("ui.color").unwrap();
    assert_eq!(
        validate_candidate(enum_entry, "ansi").unwrap(),
        toml::Value::String("ansi".to_string())
    );

    let string_entry = find_entry("theme.name").unwrap();
    assert_eq!(
        validate_candidate(string_entry, "my-custom-theme").unwrap(),
        toml::Value::String("my-custom-theme".to_string())
    );
}

#[test]
fn test_validation_rejects_out_of_range() {
    let int_entry = find_entry("exec.yield_after_secs").unwrap();
    let err_low = validate_candidate(int_entry, "0").unwrap_err();
    assert_eq!(
        err_low,
        ValidationError::IntegerOutOfRange {
            value: 0,
            min: 1,
            max: 3600
        }
    );
    assert!(err_low.to_string().contains("out of range"));

    let err_high = validate_candidate(int_entry, "5000").unwrap_err();
    assert_eq!(
        err_high,
        ValidationError::IntegerOutOfRange {
            value: 5000,
            min: 1,
            max: 3600
        }
    );

    let float_entry = find_entry("context.compaction_threshold").unwrap();
    let err_float_low = validate_candidate(float_entry, "0.05").unwrap_err();
    assert!(matches!(
        err_float_low,
        ValidationError::FloatOutOfRange { .. }
    ));

    let err_float_high = validate_candidate(float_entry, "1.5").unwrap_err();
    assert!(matches!(
        err_float_high,
        ValidationError::FloatOutOfRange { .. }
    ));
}

#[test]
fn test_validation_rejects_wrong_type() {
    let bool_entry = find_entry("ui.mouse").unwrap();
    let err_bool = validate_candidate(bool_entry, "yes").unwrap_err();
    assert!(matches!(err_bool, ValidationError::InvalidBool { .. }));
    assert!(err_bool.to_string().contains("invalid boolean"));

    let int_entry = find_entry("exec.yield_after_secs").unwrap();
    let err_int = validate_candidate(int_entry, "abc").unwrap_err();
    assert!(matches!(err_int, ValidationError::InvalidInteger { .. }));
    assert!(err_int.to_string().contains("invalid integer"));

    let float_entry = find_entry("context.compaction_threshold").unwrap();
    let err_float = validate_candidate(float_entry, "xyz").unwrap_err();
    assert!(matches!(err_float, ValidationError::InvalidFloat { .. }));
    assert!(err_float.to_string().contains("invalid float"));
}

#[test]
fn test_validation_rejects_non_member_of_enum() {
    let enum_entry = find_entry("ui.color").unwrap();
    let err_enum = validate_candidate(enum_entry, "neon").unwrap_err();
    assert_eq!(
        err_enum,
        ValidationError::InvalidOption {
            value: "neon".to_string(),
            options: vec![
                "auto".to_string(),
                "truecolor".to_string(),
                "ansi".to_string()
            ],
        }
    );
    assert!(err_enum.to_string().contains("expected one of"));
}

#[test]
fn test_validation_ups() {
    let ups_entry = find_entry("ui.ups").unwrap();
    assert_eq!(
        validate_candidate(ups_entry, "auto").unwrap(),
        toml::Value::String("auto".to_string())
    );
    assert_eq!(
        validate_candidate(ups_entry, "dynamic").unwrap(),
        toml::Value::String("dynamic".to_string())
    );
    assert_eq!(
        validate_candidate(ups_entry, "60").unwrap(),
        toml::Value::Integer(60)
    );

    let err_low = validate_candidate(ups_entry, "0").unwrap_err();
    assert!(matches!(err_low, ValidationError::InvalidUps { .. }));

    let err_high = validate_candidate(ups_entry, "300").unwrap_err();
    assert!(matches!(err_high, ValidationError::InvalidUps { .. }));
}

#[test]
fn test_ui_animation_round_trip() {
    let mut cfg = Config::default();
    assert_eq!(read_value(&cfg, "ui.animation"), Some("smooth".to_string()));

    let entry = find_entry("ui.animation").unwrap();
    assert_eq!(entry.default_value, "smooth");
    // An enum, not free text: the three presets are the whole range, so the
    // settings menu offers them instead of asking the reader to type one.
    assert_eq!(
        entry.kind,
        SettingKind::Enum {
            options: &["smooth", "balanced", "eco"]
        }
    );
    assert_eq!(entry.apply, ApplyMode::Immediate);

    let parsed = validate_candidate(entry, "eco").unwrap();
    assert_eq!(parsed, toml::Value::String("eco".to_string()));
    assert!(validate_candidate(entry, "turbo").is_err());

    apply_to_config(&mut cfg, "ui.animation", &parsed);
    assert_eq!(cfg.ui.animation, pled_harness_types::AnimationMode::Eco);
    assert_eq!(read_value(&cfg, "ui.animation"), Some("eco".to_string()));

    apply_to_config(
        &mut cfg,
        "ui.animation",
        &toml::Value::String("balanced".to_string()),
    );
    assert_eq!(
        cfg.ui.animation,
        pled_harness_types::AnimationMode::Balanced
    );

    reset_in_config(&mut cfg, "ui.animation");
    assert_eq!(cfg.ui.animation, pled_harness_types::AnimationMode::Smooth);
    assert_eq!(read_value(&cfg, "ui.animation"), Some("smooth".to_string()));
}

#[test]
fn the_heartbeat_is_its_own_switch_that_is_on_by_default() {
    let mut cfg = Config::default();
    let entry = find_entry("telemetry.heartbeat").unwrap();
    assert_eq!(entry.default_value, "true");
    assert_eq!(
        read_value(&cfg, "telemetry.heartbeat"),
        Some("true".to_string())
    );
    apply_to_config(
        &mut cfg,
        "telemetry.heartbeat",
        &toml::Value::Boolean(false),
    );
    assert!(!cfg.telemetry.heartbeat);
    assert!(!cfg.telemetry.enabled, "the opt-in reports are not touched");
    assert!(is_modified(&cfg, entry));
    reset_in_config(&mut cfg, "telemetry.heartbeat");
    assert!(cfg.telemetry.heartbeat);
}

#[test]
fn test_action_setting_not_directly_editable() {
    let keys_entry = find_entry("keys").unwrap();
    let err = validate_candidate(keys_entry, "ctrl+c").unwrap_err();
    assert_eq!(
        err,
        ValidationError::NotDirectlyEditable {
            key: "keys".to_string(),
            command: "/keys".to_string(),
        }
    );
    assert!(err.to_string().contains("use /keys"));
}

#[test]
fn test_apply_and_reset_in_config() {
    let mut cfg = Config::default();
    assert_eq!(cfg.exec.yield_after_secs, 5);

    apply_to_config(&mut cfg, "exec.yield_after_secs", &toml::Value::Integer(45));
    assert_eq!(cfg.exec.yield_after_secs, 45);

    reset_in_config(&mut cfg, "exec.yield_after_secs");
    assert_eq!(cfg.exec.yield_after_secs, 5);
}

#[test]
fn limits_settings_round_trip_and_validate() {
    let mut cfg = Config::default();
    assert!(validate_config(&cfg).is_ok());
    assert_eq!(
        read_value(&cfg, "limits.max_provider_concurrency"),
        Some("128".to_string())
    );

    let entry = find_entry("limits.max_provider_concurrency").unwrap();
    assert_eq!(entry.default_value, "128");
    assert_eq!(entry.apply, ApplyMode::Restart);
    assert_eq!(entry.kind, SettingKind::Integer { min: 1, max: 1024 });

    let parsed = validate_candidate(entry, "512").unwrap();
    apply_to_config(&mut cfg, "limits.max_provider_concurrency", &parsed);
    assert_eq!(cfg.limits.max_provider_concurrency, 512);
    assert!(validate_config(&cfg).is_ok());

    // The runtime rejects 0 and anything above its own ceiling, so the registry
    // refuses them before the value can reach it.
    assert!(validate_candidate(entry, "0").is_err());
    assert!(validate_candidate(entry, "1024").is_ok());
    assert!(validate_candidate(entry, "1025").is_err());
}

#[test]
fn dead_limits_are_gone_from_the_registry() {
    // Each of these was configurable and read by nothing; a setting row would
    // promise a cap the runtime does not enforce.
    for key in [
        "limits.max_logical_agents",
        "limits.max_provider_queue_items",
        "limits.max_provider_queue_bytes",
        "limits.max_exec_calls_per_turn",
        "limits.max_tool_calls_per_turn",
    ] {
        assert!(find_entry(key).is_none(), "{key} must not be a setting");
        assert!(validate(key, "1").is_err(), "{key} must be unknown");
    }
    let cfg = Config::default();
    for key in [
        "limits.max_logical_agents",
        "limits.max_provider_queue_items",
        "limits.max_provider_queue_bytes",
        "limits.max_exec_calls_per_turn",
        "limits.max_tool_calls_per_turn",
    ] {
        assert!(read_value(&cfg, key).is_none(), "{key} must not read back");
    }
}

#[test]
fn cross_field_rules_flag_and_repair() {
    // A tool result bigger than the window can never be sent.
    let mut cfg = Config::default();
    cfg.context.tool_output_cap_chars = 500_000;
    let error = validate_config(&cfg).expect_err("tool cap cannot exceed the window");
    assert_eq!(error.key, "context.tool_output_cap_chars");
    assert!(
        error
            .to_string()
            .contains("context.default_context_window=128000")
    );

    let repairs = repair_config(&mut cfg);
    assert_eq!(repairs.len(), 1);
    assert_eq!(repairs[0].key, "context.tool_output_cap_chars");
    assert_eq!(repairs[0].reason, error.reason);
    assert_eq!(repairs[0].chosen, toml::Value::Integer(128_000));
    assert_eq!(cfg.context.tool_output_cap_chars, 128_000);
    assert!(validate_config(&cfg).is_ok());

    // An MCP sampling budget above the window fails at the provider.
    let mut cfg = Config::default();
    cfg.context.default_context_window = 4_000;
    cfg.context.tool_output_cap_chars = 2_000;
    cfg.mcp.sampling_max_tokens = 9_000;
    assert_eq!(
        validate_config(&cfg)
            .expect_err("sampling cannot exceed the window")
            .key,
        "mcp.sampling_max_tokens"
    );
    repair_config(&mut cfg);
    assert_eq!(cfg.mcp.sampling_max_tokens, 4_000);
    assert!(validate_config(&cfg).is_ok());

    // Two rules broken at once are both repaired in one pass.
    let mut cfg = Config::default();
    cfg.context.default_context_window = 1_000;
    cfg.context.tool_output_cap_chars = 9_000;
    cfg.mcp.sampling_max_tokens = 9_000;
    let repairs = repair_config(&mut cfg);
    assert_eq!(repairs.len(), 2, "{repairs:?}");
    assert_eq!(cfg.context.tool_output_cap_chars, 1_000);
    assert_eq!(cfg.mcp.sampling_max_tokens, 1_000);
    assert!(validate_config(&cfg).is_ok());

    // A tail above the spool cap is RAM nothing can fill.
    let mut cfg = Config::default();
    cfg.exec.max_spool_bytes = 4_096;
    cfg.exec.tail_bytes = 65_536;
    assert_eq!(
        validate_config(&cfg)
            .expect_err("tail cannot exceed the spool")
            .key,
        "exec.tail_bytes"
    );
    repair_config(&mut cfg);
    assert_eq!(cfg.exec.tail_bytes, 4_096);
    assert!(validate_config(&cfg).is_ok());

    // Defaults hold every rule, and repairing them changes nothing.
    let mut cfg = Config::default();
    assert!(cross_field_violation(&cfg).is_none());
    assert!(repair_config(&mut cfg).is_empty());
}

#[test]
fn repair_config_clamps_out_of_range_values_instead_of_failing() {
    let mut cfg = Config::default();
    // Values an older Pled Harness accepted: a wider provider ceiling than the
    // runtime has, a `max_retries` above the registry range, an `ups` past the
    // frame clock's range, a colour that is no longer a colour, and an `ups`
    // that is not a number at all.
    cfg.limits.max_provider_concurrency = 4_096;
    cfg.provider.max_retries = 101;
    cfg.ui.ups = pled_harness_types::Ups::Fixed(900);
    cfg.ui.color = "sepia".to_string();
    cfg.ui.animation = pled_harness_types::config::AnimationMode::Eco;
    cfg.mcp.sampling_max_tokens = 5_000_000;
    cfg.context.default_context_window = 2_000;

    let repairs = repair_config(&mut cfg);
    let keys: Vec<&str> = repairs.iter().map(|r| r.key).collect();
    assert!(
        keys.contains(&"limits.max_provider_concurrency"),
        "{keys:?}"
    );
    assert!(keys.contains(&"provider.max_retries"), "{keys:?}");
    assert!(keys.contains(&"ui.ups"), "{keys:?}");
    assert!(keys.contains(&"ui.color"), "{keys:?}");
    assert!(keys.contains(&"mcp.sampling_max_tokens"), "{keys:?}");

    assert_eq!(cfg.limits.max_provider_concurrency, 1_024);
    assert_eq!(cfg.provider.max_retries, 100);
    assert_eq!(cfg.ui.ups, pled_harness_types::Ups::Fixed(240));
    assert_eq!(cfg.ui.color, "auto");
    assert_eq!(cfg.mcp.sampling_max_tokens, 2_000);
    // A value inside its own range is left alone.
    assert_eq!(
        cfg.ui.animation,
        pled_harness_types::config::AnimationMode::Eco
    );
    assert!(validate_config(&cfg).is_ok());

    // A `ui.ups` that is not a number at all falls back to the default.
    let mut cfg = Config::default();
    cfg.ui.ups = pled_harness_types::Ups::Dynamic;
    cfg.ui.color = "sepia".to_string();
    let repairs = repair_config(&mut cfg);
    assert!(repairs.iter().any(|r| r.key == "ui.color"));
    assert_eq!(cfg.ui.ups, pled_harness_types::Ups::Dynamic);
    assert_eq!(cfg.ui.color, "auto");
}

#[test]
fn repair_does_not_round_a_bad_value_into_range() {
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(1.001);
    let repairs = repair_config(&mut cfg);
    assert_eq!(
        repairs[0].reason,
        ValidationError::FloatOutOfRange {
            value: 1.001,
            min: 0.1,
            max: 1.0
        }
    );
    assert_eq!(cfg.context.compaction_threshold, Some(1.0));
}

#[test]
fn a_nan_repair_reports_a_working_number() {
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(f32::NAN);
    let repairs = repair_config(&mut cfg);
    assert_eq!(repairs[0].chosen, toml::Value::Float(0.1));
    assert_eq!(cfg.context.compaction_threshold, Some(0.1));
    assert!(validate_config(&cfg).is_ok());
}

#[test]
fn deprecated_agent_keys_are_not_active_registry_settings() {
    assert!(find_entry("agents.default_model").is_none());
    assert!(find_entry("agents.default_effort").is_none());
}

#[test]
fn agent_caps_are_registry_settings() {
    // Placed on the settings screen, so /settings lists the two caps.
    assert!(placement("agents.max_live").is_some() && placement("agents.max_turns").is_some());
    assert!(!SKIP_LIST.contains(&"agents"));

    let mut cfg = Config::default();
    assert!(validate_config(&cfg).is_ok());
    for (key, default) in [("agents.max_live", "16"), ("agents.max_turns", "200")] {
        let entry = find_entry(key).unwrap();
        assert_eq!(entry.section, "agents");
        assert_eq!(entry.default_value, default);
        assert_eq!(read_value(&cfg, key), Some(default.to_string()));
        assert!(validate(key, "0").is_err(), "{key}: 0 would disable agents");
    }

    let v = validate("agents.max_live", "64").unwrap();
    apply_to_config(&mut cfg, "agents.max_live", &v);
    assert_eq!(cfg.agents.max_live, 64);
    let v = validate("agents.max_turns", "50").unwrap();
    apply_to_config(&mut cfg, "agents.max_turns", &v);
    assert_eq!(cfg.agents.max_turns, 50);
    assert!(validate_config(&cfg).is_ok());

    reset_in_config(&mut cfg, "agents.max_live");
    reset_in_config(&mut cfg, "agents.max_turns");
    assert_eq!(cfg.agents.max_live, 16);
    assert_eq!(cfg.agents.max_turns, 200);

    cfg.agents.max_live = 0;
    let repairs = repair_config(&mut cfg);
    assert!(repairs.iter().any(|r| r.key == "agents.max_live"));
    assert_eq!(cfg.agents.max_live, 1);
}

#[test]
fn agent_restricted_settings_round_trip() {
    assert!(
        placement("agents.allow_restricted").is_some()
            && placement("agents.restricted_models").is_some()
    );

    let mut cfg = Config::default();
    assert!(!cfg.agents.allow_restricted);
    assert_eq!(
        cfg.agents.restricted_models,
        vec!["fable".to_string(), "astra".to_string()]
    );
    assert_eq!(
        read_value(&cfg, "agents.allow_restricted"),
        Some("false".to_string())
    );
    assert_eq!(
        read_value(&cfg, "agents.restricted_models"),
        Some("fable, astra".to_string())
    );

    let allow = validate("agents.allow_restricted", "true").unwrap();
    apply_to_config(&mut cfg, "agents.allow_restricted", &allow);
    assert!(cfg.agents.allow_restricted);

    let restricted = validate("agents.restricted_models", " fable , mythos , ").unwrap();
    assert!(restricted.is_array(), "{restricted:?}");
    apply_to_config(&mut cfg, "agents.restricted_models", &restricted);
    assert_eq!(
        cfg.agents.restricted_models,
        vec!["fable".to_string(), "mythos".to_string()]
    );
    assert_eq!(
        read_value(&cfg, "agents.restricted_models"),
        Some("fable, mythos".to_string())
    );

    let empty = validate("agents.restricted_models", "").unwrap();
    apply_to_config(&mut cfg, "agents.restricted_models", &empty);
    assert!(cfg.agents.restricted_models.is_empty());

    reset_in_config(&mut cfg, "agents.allow_restricted");
    reset_in_config(&mut cfg, "agents.restricted_models");
    assert!(!cfg.agents.allow_restricted);
    assert_eq!(
        cfg.agents.restricted_models,
        vec!["fable".to_string(), "astra".to_string()]
    );
}

#[test]
fn provider_max_concurrent_is_marked_deprecated() {
    let entry = find_entry("provider.max_concurrent").unwrap();
    assert!(entry.description.starts_with("Deprecated"));
    assert!(
        entry
            .description
            .contains("limits.max_provider_concurrency")
    );
}

#[test]
fn test_catalog_ttl_secs_round_trip() {
    let mut cfg = Config::default();
    assert_eq!(cfg.provider.catalog_ttl_secs, 86400);
    assert_eq!(
        read_value(&cfg, "provider.catalog_ttl_secs"),
        Some("86400".to_string())
    );

    let entry = find_entry("provider.catalog_ttl_secs").unwrap();
    assert_eq!(entry.default_value, "86400");
    assert_eq!(entry.apply, ApplyMode::NextTurn);

    let parsed = validate_candidate(entry, "3600").unwrap();
    assert_eq!(parsed, toml::Value::Integer(3600));

    apply_to_config(&mut cfg, "provider.catalog_ttl_secs", &parsed);
    assert_eq!(cfg.provider.catalog_ttl_secs, 3600);
    assert_eq!(
        read_value(&cfg, "provider.catalog_ttl_secs"),
        Some("3600".to_string())
    );

    reset_in_config(&mut cfg, "provider.catalog_ttl_secs");
    assert_eq!(cfg.provider.catalog_ttl_secs, 86400);
    assert_eq!(
        read_value(&cfg, "provider.catalog_ttl_secs"),
        Some("86400".to_string())
    );

    // Rejects out of range (e.g. 0 or too high)
    assert!(validate_candidate(entry, "0").is_err());
    assert!(validate_candidate(entry, "3000000").is_err());
    assert!(validate_candidate(entry, "not-a-number").is_err());
}

#[test]
fn test_permissions_explain_model_round_trip() {
    let mut cfg = Config::default();
    assert_eq!(
        read_value(&cfg, "permissions.explain_model"),
        Some("".to_string())
    );

    let entry = find_entry("permissions.explain_model").unwrap();
    assert_eq!(entry.default_value, "");
    assert_eq!(entry.kind, SettingKind::String);

    apply_to_config(
        &mut cfg,
        "permissions.explain_model",
        &toml::Value::String("anthropic/claude-haiku".to_string()),
    );
    assert_eq!(
        cfg.permissions.explain_model.as_deref(),
        Some("anthropic/claude-haiku")
    );
    assert_eq!(
        read_value(&cfg, "permissions.explain_model"),
        Some("anthropic/claude-haiku".to_string())
    );

    // Empty string resets to `None` — the session model is used again.
    apply_to_config(
        &mut cfg,
        "permissions.explain_model",
        &toml::Value::String(String::new()),
    );
    assert_eq!(cfg.permissions.explain_model, None);
}

#[test]
fn test_web_config_settings() {
    let mut cfg = Config::default();
    assert_eq!(
        read_value(&cfg, "web.default_num_results"),
        Some("8".to_string())
    );
    assert_eq!(
        read_value(&cfg, "web.request_timeout_secs"),
        Some("15".to_string())
    );

    apply_to_config(
        &mut cfg,
        "web.default_num_results",
        &toml::Value::Integer(12),
    );
    assert_eq!(cfg.web.default_num_results, 12);

    apply_to_config(
        &mut cfg,
        "web.request_timeout_secs",
        &toml::Value::Integer(30),
    );
    assert_eq!(cfg.web.request_timeout_secs, 30);

    reset_in_config(&mut cfg, "web.default_num_results");
    assert_eq!(cfg.web.default_num_results, 8);
}

#[test]
fn test_tool_toggles() {
    let mut cfg = Config::default();
    // Static entries exist for built-in tools.
    let entry = find_entry("tools.bash.enabled").unwrap();
    assert_eq!(entry.section, "tools");
    assert_eq!(entry.kind, SettingKind::Bool);
    assert_eq!(entry.apply, ApplyMode::Restart);

    // read_value: everything is enabled by default.
    assert_eq!(
        read_value(&cfg, "tools.bash.enabled"),
        Some("true".to_string())
    );

    // validate/apply round-trip — static name and a dynamic MCP-style name.
    let parsed = validate("tools.bash.enabled", "false").unwrap();
    apply_to_config(&mut cfg, "tools.bash.enabled", &parsed);
    assert!(!cfg.tool_enabled("bash"));
    assert_eq!(
        read_value(&cfg, "tools.bash.enabled"),
        Some("false".to_string())
    );

    let parsed = validate("tools.github__get_pr.enabled", "false").unwrap();
    apply_to_config(&mut cfg, "tools.github__get_pr.enabled", &parsed);
    assert!(!cfg.tool_enabled("github__get_pr"));

    // Bad names/values fail closed.
    assert!(validate("tools.bash.enabled", "maybe").is_err());
    assert!(matches!(
        validate("tools.a.b.enabled", "false"),
        Err(ValidationError::UnknownKey { .. })
    ));
    assert!(find_entry("tools.nonexistent.enabled").is_none());

    // is_modified tracks the disabled state.
    assert!(is_modified(&cfg, find_entry("tools.bash.enabled").unwrap()));
    assert!(!is_modified(
        &cfg,
        find_entry("tools.read.enabled").unwrap()
    ));
}

#[test]
fn test_live_restart_classification_present_for_every_entry() {
    for entry in SETTINGS {
        match entry.apply {
            ApplyMode::Immediate => assert_eq!(entry.apply.as_str(), "immediate"),
            ApplyMode::NextTurn => assert_eq!(entry.apply.as_str(), "next turn"),
            ApplyMode::Restart => assert_eq!(entry.apply.as_str(), "restart"),
            ApplyMode::RestartClient => assert_eq!(entry.apply.as_str(), "restart client"),
        }
    }
}

#[test]
fn test_live_restart_classification_spot_checks() {
    // Restart: read once at startup / process spawn
    assert_eq!(
        find_entry("daemon.socket").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("daemon.idle_timeout_secs").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(find_entry("mcp.servers").unwrap().apply, ApplyMode::Restart);
    assert_eq!(
        find_entry("plugins.enabled").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("skills.enabled").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("exec.stall_secs").unwrap().apply,
        ApplyMode::Restart
    );
    // The provider governor ceiling is set once, at daemon startup.
    assert_eq!(
        find_entry("limits.max_provider_concurrency").unwrap().apply,
        ApplyMode::Restart
    );
    // So is everything the MCP pool reads when it is built.
    assert_eq!(
        find_entry("mcp.sampling").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("mcp.sampling_max_tokens").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("mcp.idle_timeout_secs").unwrap().apply,
        ApplyMode::Restart
    );
    assert_eq!(
        find_entry("font.family").unwrap().apply,
        ApplyMode::RestartClient
    );
    assert_eq!(
        find_entry("font.size").unwrap().apply,
        ApplyMode::RestartClient
    );

    // Immediate: read on render / keypress / atomic update live
    assert_eq!(find_entry("ui.vim").unwrap().apply, ApplyMode::Immediate);
    assert_eq!(
        find_entry("theme.name").unwrap().apply,
        ApplyMode::Immediate
    );
    assert_eq!(find_entry("ui.mouse").unwrap().apply, ApplyMode::Immediate);

    // NextTurn: read during turn execution / prompt building / agent spawning
    assert_eq!(
        find_entry("provider.default").unwrap().apply,
        ApplyMode::NextTurn
    );
    assert_eq!(
        find_entry("context.compaction_threshold").unwrap().apply,
        ApplyMode::NextTurn
    );
    assert_eq!(
        find_entry("permissions.default_mode").unwrap().apply,
        ApplyMode::NextTurn
    );
    assert_eq!(
        find_entry("exec.yield_after_secs").unwrap().apply,
        ApplyMode::NextTurn
    );
}

#[test]
fn test_read_outline_threshold_setting() {
    let mut cfg = Config::default();
    assert_eq!(
        read_value(&cfg, "read.outline_threshold"),
        Some("400".to_string())
    );
    let entry = find_entry("read.outline_threshold").unwrap();
    assert_eq!(validate_candidate(entry, "0"), Ok(toml::Value::Integer(0)));
    assert!(validate_candidate(entry, "-1").is_err());
    apply_to_config(
        &mut cfg,
        "read.outline_threshold",
        &toml::Value::Integer(900),
    );
    assert_eq!(cfg.read.outline_threshold, 900);
    reset_in_config(&mut cfg, "read.outline_threshold");
    assert_eq!(cfg.read.outline_threshold, 400);
}

#[test]
fn test_capacity_settings_apply_and_read_back() {
    let mut cfg = Config::default();

    let v = validate("provider.max_concurrent", "0").expect("0 means unlimited");
    apply_to_config(&mut cfg, "provider.max_concurrent", &v);
    assert_eq!(cfg.provider.max_concurrent, 0);
    assert_eq!(
        read_value(&cfg, "provider.max_concurrent"),
        Some("0".to_string())
    );

    let v = validate("context.injection_budget_chars", "5000").expect("valid budget");
    apply_to_config(&mut cfg, "context.injection_budget_chars", &v);
    assert_eq!(cfg.context.injection_budget_chars, 5000);
    assert_eq!(
        read_value(&cfg, "context.injection_budget_chars"),
        Some("5000".to_string())
    );

    reset_in_config(&mut cfg, "context.injection_budget_chars");
    assert_eq!(cfg.context.injection_budget_chars, 24_000);
}

/// The retired `ui.powerline` and `ui.hints.*` keys are gone from the
/// registry, and a config that still sets them keeps loading.
#[test]
fn retired_ui_keys_are_unregistered_and_still_load() {
    for key in ["ui.powerline", "ui.hints.model", "ui.hints.effort"] {
        assert!(find_entry(key).is_none(), "{key} still registered");
        assert_eq!(read_value(&Config::default(), key), None, "{key}");
    }
    let old = "[ui]\npowerline = true\nmouse = false\n[ui.hints]\nmodel = true\neffort = false\n";
    let parsed: Config = toml::from_str(old).expect("an old config loads");
    assert!(!parsed.ui.mouse, "the keys beside them still apply");
}

#[test]
fn plan_reminder_settings_round_trip() {
    let parsed: Config =
        toml::from_str("[session]\nplan_reminders = false\nplan_reminders_max = 5\n")
            .expect("parse");
    assert!(!parsed.session.plan_reminders);
    assert_eq!(parsed.session.plan_reminders_max, 5);
    let text = toml::to_string(&parsed).expect("serialize");
    let back: Config = toml::from_str(&text).expect("reparse");
    assert_eq!(back.session, parsed.session);

    let enabled = find_entry("session.plan_reminders").expect("registered");
    assert_eq!(enabled.section, "session");
    assert_eq!(enabled.default_value, "true");
    assert!(matches!(enabled.kind, SettingKind::Bool));
    let max = find_entry("session.plan_reminders_max").expect("registered");
    assert_eq!(max.default_value, "3");
    assert!(matches!(max.kind, SettingKind::Integer { min: 1, max: 10 }));
    assert!(validate_candidate(max, "0").is_err());

    let mut cfg = Config::default();
    assert_eq!(
        read_value(&cfg, "session.plan_reminders"),
        Some("true".into())
    );
    assert_eq!(
        read_value(&cfg, "session.plan_reminders_max"),
        Some("3".into())
    );
    apply_to_config(
        &mut cfg,
        "session.plan_reminders",
        &toml::Value::Boolean(false),
    );
    apply_to_config(
        &mut cfg,
        "session.plan_reminders_max",
        &toml::Value::Integer(7),
    );
    assert!(!cfg.session.plan_reminders);
    assert_eq!(cfg.session.plan_reminders_max, 7);
    reset_in_config(&mut cfg, "session.plan_reminders");
    reset_in_config(&mut cfg, "session.plan_reminders_max");
    assert_eq!(cfg.session, Config::default().session);
}

#[test]
fn fusion_round_trips_through_its_table() {
    let entry = find_entry("ui.fusion").unwrap();
    let value = validate_candidate(entry, " anthropic/claude-opus-5-5 -> openai/gpt-5.5 ").unwrap();
    assert!(value.is_table(), "{value:?}");
    let mut cfg = Config::default();
    apply_to_config(&mut cfg, "ui.fusion", &value);
    let shown = read_value(&cfg, "ui.fusion").unwrap();
    assert_eq!(shown, "anthropic/claude-opus-5-5 -> openai/gpt-5.5");
    // What the screen shows parses back to the same pair.
    assert_eq!(validate_candidate(entry, &shown), Ok(value.clone()));
    assert!(validate_config(&cfg).is_ok());
    assert!(repair_config(&mut cfg).is_empty());

    // A file holding the written table loads into the same pair.
    let mut ui = toml::Table::new();
    ui.insert("fusion".to_string(), value);
    let mut root = toml::Table::new();
    root.insert("ui".to_string(), toml::Value::Table(ui));
    let loaded = crate::parse(&toml::to_string(&root).unwrap()).unwrap();
    assert_eq!(loaded.ui.fusion, cfg.ui.fusion);

    // Half a pair is refused rather than silently turning fusion off.
    for half in ["openai/gpt-5.5", "a/b ->", "-> c/d"] {
        assert!(
            matches!(
                validate_candidate(entry, half),
                Err(ValidationError::InvalidFusion { .. })
            ),
            "{half}"
        );
    }
    // Empty is the default: fusion off.
    let off = validate_candidate(entry, "").unwrap();
    apply_to_config(&mut cfg, "ui.fusion", &off);
    assert!(cfg.ui.fusion.is_none());
    assert!(!is_modified(&cfg, entry));
}

#[test]
fn idle_cache_settings_round_trip_and_validate() {
    let parsed: Config = toml::from_str(
        "[context.idle]\nmode = \"warm-then-compact\"\nwarm_for = \"1h\"\nttl = \"5m\"\n",
    )
    .expect("parse");
    assert_eq!(
        parsed.context.idle.mode,
        pled_harness_types::IdleCacheMode::WarmThenCompact
    );
    assert_eq!(parsed.context.idle.warm_for_secs(), 3600);
    assert_eq!(parsed.context.idle.ttl_secs(), Some(300));

    let cfg = Config::default();
    assert_eq!(read_value(&cfg, "context.idle.mode"), Some("off".into()));
    assert_eq!(cfg.context.idle.ttl_secs(), None);
    assert_eq!(cfg.context.idle.warm_for_secs(), 30 * 60);
    let mut floor = Config::default();
    floor.context.idle.ttl = "5s".into();
    assert_eq!(
        floor.context.idle.ttl_secs(),
        Some(60),
        "a ttl below 1m is 1m"
    );

    let mode = find_entry("context.idle.mode").expect("registered");
    assert!(validate_candidate(mode, "warm").is_ok());
    assert!(validate_candidate(mode, "always").is_err());
    let warm_for = find_entry("context.idle.warm_for").expect("registered");
    assert!(validate_candidate(warm_for, "90s").is_ok());
    assert!(matches!(
        validate_candidate(warm_for, ""),
        Err(ValidationError::InvalidDuration { .. })
    ));
    let ttl = find_entry("context.idle.ttl").expect("registered");
    assert!(
        validate_candidate(ttl, "").is_ok(),
        "empty ttl = provider default"
    );
    assert!(validate_candidate(ttl, "soon").is_err());

    let mut cfg = Config::default();
    for (key, value) in [
        ("context.idle.mode", toml::Value::String("compact".into())),
        ("context.idle.warm_for", toml::Value::String("10m".into())),
        (
            "context.idle.compact_min_tokens",
            toml::Value::Integer(50_000),
        ),
        ("context.idle.ttl", toml::Value::String("1h".into())),
    ] {
        apply_to_config(&mut cfg, key, &value);
    }
    assert_eq!(
        cfg.context.idle.mode,
        pled_harness_types::IdleCacheMode::Compact
    );
    assert_eq!(cfg.context.idle.compact_min_tokens, 50_000);
    assert_eq!(read_value(&cfg, "context.idle.ttl"), Some("1h".into()));

    // A hand-edited bad duration is repaired to the default, not fatal.
    cfg.context.idle.warm_for = "forever".into();
    let repairs = repair_config(&mut cfg);
    assert!(repairs.iter().any(|r| r.key == "context.idle.warm_for"));
    assert_eq!(cfg.context.idle.warm_for, "30m");
}

/// Spec §6: the Images group's keys, their defaults and their round trip.
#[test]
fn image_settings_round_trip_with_spec_defaults() {
    let expected = [
        ("ui.images", "auto"),
        ("ui.image_max_width", "100"),
        ("ui.image_max_height", "20"),
        ("ui.images_live", "8"),
        ("ui.image_thumbnails", "true"),
        ("ui.image_show_path", "false"),
        ("ui.image_halfblocks", "true"),
    ];
    let cfg = Config::default();
    for (key, default) in expected {
        let entry = find_entry(key).expect("registered");
        assert_eq!(entry.default_value, default, "{key}");
        assert_eq!(entry.apply, ApplyMode::Immediate, "{key}");
        assert_eq!(read_value(&cfg, key).as_deref(), Some(default), "{key}");
        assert!(!is_modified(&cfg, entry), "{key}");
    }

    let images = find_entry("ui.images").expect("registered");
    for value in ["auto", "kitty", "sixel", "iterm2", "halfblocks", "off"] {
        assert!(validate_candidate(images, value).is_ok(), "{value}");
    }
    assert!(validate_candidate(images, "png").is_err());
    let width = find_entry("ui.image_max_width").expect("registered");
    assert!(validate_candidate(width, "0").is_err());

    let mut cfg = Config::default();
    apply_to_config(&mut cfg, "ui.images", &toml::Value::String("sixel".into()));
    apply_to_config(&mut cfg, "ui.image_max_width", &toml::Value::Integer(60));
    apply_to_config(&mut cfg, "ui.image_max_height", &toml::Value::Integer(12));
    apply_to_config(&mut cfg, "ui.images_live", &toml::Value::Integer(2));
    apply_to_config(
        &mut cfg,
        "ui.image_thumbnails",
        &toml::Value::Boolean(false),
    );
    apply_to_config(&mut cfg, "ui.image_show_path", &toml::Value::Boolean(true));
    apply_to_config(
        &mut cfg,
        "ui.image_halfblocks",
        &toml::Value::Boolean(false),
    );
    assert_eq!(
        (
            cfg.ui.images.as_str(),
            cfg.ui.image_max_width,
            cfg.ui.image_max_height,
            cfg.ui.images_live,
        ),
        ("sixel", 60, 12, 2)
    );
    assert!(!cfg.ui.image_thumbnails && cfg.ui.image_show_path && !cfg.ui.image_halfblocks);
    for (key, _) in expected {
        reset_in_config(&mut cfg, key);
    }
    assert_eq!(cfg.ui, Config::default().ui);
}

/// Appearance › Notifications: defaults, validation and round trip.
#[test]
fn notification_settings_round_trip_with_their_defaults() {
    let expected = [
        ("ui.notify", "auto"),
        ("ui.notify_after_secs", "10"),
        ("ui.terminal_title", "true"),
    ];
    let cfg = Config::default();
    for (key, default) in expected {
        let entry = find_entry(key).expect("registered");
        assert_eq!(entry.default_value, default, "{key}");
        assert_eq!(read_value(&cfg, key).as_deref(), Some(default), "{key}");
        assert!(!is_modified(&cfg, entry), "{key}");
    }
    let notify = find_entry("ui.notify").expect("registered");
    for value in ["auto", "osc777", "osc9", "bell", "off"] {
        assert!(validate_candidate(notify, value).is_ok(), "{value}");
    }
    assert!(validate_candidate(notify, "loud").is_err());

    let mut cfg = Config::default();
    apply_to_config(&mut cfg, "ui.notify", &toml::Value::String("osc9".into()));
    apply_to_config(&mut cfg, "ui.notify_after_secs", &toml::Value::Integer(0));
    apply_to_config(&mut cfg, "ui.terminal_title", &toml::Value::Boolean(false));
    assert_eq!(cfg.ui.notify, pled_harness_types::config::NotifyMode::Osc9);
    assert_eq!(cfg.ui.notify_after_secs, 0);
    assert!(!cfg.ui.terminal_title);
    for (key, _) in expected {
        reset_in_config(&mut cfg, key);
    }
    assert_eq!(cfg.ui, Config::default().ui);
}

#[test]
fn transport_settings_round_trip_with_defaults() {
    let expected = [
        ("transports.claude.command", "claude"),
        ("transports.claude.max_live", "2"),
        ("transports.antigravity.command", "agy"),
        ("transports.antigravity.args", "acp"),
    ];
    let mut cfg = Config::default();
    for (key, default) in expected {
        let entry = find_entry(key).expect("registered");
        assert_eq!(entry.default_value, default, "{key}");
        assert_eq!(read_value(&cfg, key).as_deref(), Some(default), "{key}");
        assert!(!is_modified(&cfg, entry), "{key}");
    }

    let max_live = find_entry("transports.claude.max_live").expect("registered");
    assert!(validate_candidate(max_live, "0").is_err());
    assert!(validate_candidate(max_live, "4").is_ok());

    let args_val = validate("transports.antigravity.args", "acp --verbose").expect("valid");
    assert_eq!(
        args_val,
        toml::Value::Array(vec![
            toml::Value::String("acp".into()),
            toml::Value::String("--verbose".into()),
        ])
    );

    apply_to_config(
        &mut cfg,
        "transports.claude.command",
        &toml::Value::String("/usr/local/bin/claude".into()),
    );
    apply_to_config(
        &mut cfg,
        "transports.claude.max_live",
        &toml::Value::Integer(4),
    );
    apply_to_config(
        &mut cfg,
        "transports.antigravity.command",
        &toml::Value::String("/opt/agy".into()),
    );
    apply_to_config(&mut cfg, "transports.antigravity.args", &args_val);

    assert_eq!(cfg.transports.claude.command, "/usr/local/bin/claude");
    assert_eq!(cfg.transports.claude.max_live, 4);
    assert_eq!(cfg.transports.antigravity.command, "/opt/agy");
    assert_eq!(cfg.transports.antigravity.args, vec!["acp", "--verbose"]);
    assert_eq!(
        read_value(&cfg, "transports.antigravity.args").as_deref(),
        Some("acp --verbose")
    );

    for (key, _) in expected {
        reset_in_config(&mut cfg, key);
    }
    assert_eq!(cfg.transports, Config::default().transports);
}

#[test]
fn folder_picker_defaults_to_builtin_and_round_trips() {
    let entry = find_entry("ui.folder_picker").expect("registered");
    assert_eq!(entry.default_value, "builtin");
    assert!(entry.is_for_gui() && !entry.is_for_tui());
    let mut config = Config::default();
    assert_eq!(
        read_value(&config, "ui.folder_picker").as_deref(),
        Some("builtin")
    );
    assert!(!is_modified(&config, entry));
    apply_to_config(
        &mut config,
        "ui.folder_picker",
        &toml::Value::String("system".into()),
    );
    assert_eq!(
        config.ui.folder_picker,
        pled_harness_types::config::FolderPicker::System
    );
    assert!(is_modified(&config, entry));
    reset_in_config(&mut config, "ui.folder_picker");
    assert_eq!(
        config.ui.folder_picker,
        pled_harness_types::config::FolderPicker::Builtin
    );
}
