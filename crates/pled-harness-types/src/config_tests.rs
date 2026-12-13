//! Configuration defaults, overrides and serde compatibility.

use std::time::Duration;

use super::*;
use crate::state::Mode;

#[test]
fn empty_toml_gives_defaults() {
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.exec.yield_after_secs, 5);
    assert_eq!(cfg.limits.max_provider_concurrency, 128);
    assert_eq!(cfg.provider.catalog_ttl_secs, 86400);
    assert!(cfg.provider.proxy.is_none());
    assert_eq!(cfg.permissions.default_mode, Mode::Build);
    assert_eq!(cfg.ui.ups, Ups::Fixed(10));
    assert_eq!(cfg.ui.animation, AnimationMode::Smooth);
    assert_eq!(cfg.ui.images, "auto");
    assert!(cfg.ui.images_enabled());
    assert!(!cfg.ui.vim);
    assert!(cfg.skills.enabled);
    assert!(cfg.skills.dirs.is_empty());
    assert_eq!(cfg.skills.max_body_bytes, 16384);
    assert!(cfg.session.plan_reminders);
    assert_eq!(cfg.session.plan_reminders_max, 3);
    assert_eq!(cfg.ui.animation, AnimationMode::Smooth);
    // Named serde defaults, checked through a *parse*: a bare
    // `#[serde(default)]` on these would resolve to the field type's zero
    // and never reach the container's default, which is how a configured
    // ceiling silently stopped being split.
    assert_eq!(cfg.ui.shimmer, ShimmerMode::Classic);
    assert_eq!(cfg.ui.tool_memory_percent, TOOL_MEMORY_DEFAULT_PERCENT);
    assert!(cfg.ui.tool_memory_split_sessions);
    assert_eq!(cfg.ui.analyze_checkpoint_every, ANALYZE_CHECKPOINT_DEFAULT);
    assert!(cfg.ui.fusion.is_none());
    assert_eq!(cfg.web.default_num_results, 8);
    assert_eq!(cfg.web.request_timeout_secs, 15);
    assert_eq!(cfg.mcp.idle_timeout_secs, 300);
    assert!(cfg.default_route().is_none());
    assert!(cfg.hooks.pre_tool_use.is_empty());
    assert!(cfg.hooks.post_tool_use.is_empty());
    assert!(cfg.hooks.session_start.is_empty());
    assert!(cfg.hooks.session_end.is_empty());
    assert!(cfg.hooks.notification.is_empty());
    assert!(cfg.tools.is_empty());
}

#[test]
fn removed_limits_are_ignored_rather_than_fatal() {
    // Every key the old `[limits]` table carried is gone from the schema.
    // An old config.toml must still load, whatever it put there.
    let stale: Config = serde_json::from_value(serde_json::json!({
        "limits": {
            "max_logical_agents": "many",
            "max_provider_queue_items": 8192,
            "max_provider_queue_bytes": 134217728,
            "max_exec_calls_per_turn": 64,
            "max_tool_calls_per_turn": 512,
        }
    }))
    .expect("unknown [limits] keys must not fail deserialization");
    assert_eq!(stale.limits, LimitsConfig::default());

    // A stale concurrency value out of the runtime's range is kept as read
    // here; the load path (`pled-harness-config`) is what clamps it.
    let stale: Config = serde_json::from_value(
        serde_json::json!({ "limits": { "max_provider_concurrency": 4096 } }),
    )
    .expect("out-of-range concurrency must still deserialize");
    assert_eq!(stale.limits.max_provider_concurrency, 4096);
}

#[test]
fn tool_toggles_parse_and_query() {
    // Same shape as `[tools.bash] enabled = false` in config.toml.
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "tools": {
            "bash": { "enabled": false },
            "github__get_pr": { "enabled": false },
            "read": {},
        }
    }))
    .unwrap();
    assert!(!cfg.tool_enabled("bash"));
    assert!(!cfg.tool_enabled("github__get_pr"));
    // A present-but-empty table means enabled; absent tools are enabled.
    assert!(cfg.tool_enabled("read"));
    assert!(cfg.tool_enabled("grep"));
    let mut disabled: Vec<&str> = cfg.disabled_tool_names().collect();
    disabled.sort();
    assert_eq!(disabled, ["bash", "github__get_pr"]);
}

#[test]
fn hooks_config_parses() {
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "hooks": {
            "pre_tool_use": [
                { "matcher": "bash|edit", "command": "./check.sh", "timeout_secs": 5 },
                { "command": "echo all" }
            ],
            "notification": [{ "matcher": ".*", "command": "notify-send hi" }]
        }
    }))
    .unwrap();
    assert_eq!(cfg.hooks.pre_tool_use.len(), 2);
    assert_eq!(cfg.hooks.pre_tool_use[0].matcher, "bash|edit");
    assert_eq!(cfg.hooks.pre_tool_use[0].command, "./check.sh");
    assert_eq!(cfg.hooks.pre_tool_use[0].timeout_secs, 5);
    // Absent fields take the HookRule defaults.
    assert_eq!(cfg.hooks.pre_tool_use[1].matcher, "");
    assert_eq!(cfg.hooks.pre_tool_use[1].timeout_secs, 10);
    assert_eq!(cfg.hooks.notification.len(), 1);
}

#[test]
fn proxy_config_serde() {
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "provider": { "proxy": "http://global-proxy:8080" },
        "providers": {
            "custom": { "base_url": "https://custom.api/v1", "proxy": "socks5://127.0.0.1:1080" },
            "direct": { "base_url": "https://direct.api/v1", "proxy": "none" },
            "defaulted": { "base_url": "https://defaulted.api/v1" }
        }
    }))
    .unwrap();
    assert_eq!(
        cfg.provider.proxy.as_deref(),
        Some("http://global-proxy:8080")
    );
    assert_eq!(
        cfg.providers["custom"].proxy.as_deref(),
        Some("socks5://127.0.0.1:1080")
    );
    assert_eq!(cfg.providers["direct"].proxy.as_deref(), Some("none"));
    assert_eq!(cfg.providers["defaulted"].proxy, None);
}

#[test]
fn ui_images_off() {
    let cfg: Config = serde_json::from_str(r#"{"ui": {"images": "off"}}"#).unwrap();
    assert_eq!(cfg.ui.images, "off");
    assert!(!cfg.ui.images_enabled());
}

/// The image settings default to spec §6 when absent, and a partial table
/// keeps the defaults of the keys it leaves out.
#[test]
fn ui_image_settings_defaults() {
    let cfg: Config = serde_json::from_str(r#"{"ui": {"image_show_path": true}}"#).unwrap();
    assert_eq!(cfg.ui.images, "auto");
    assert_eq!(cfg.ui.image_max_width, 100);
    assert_eq!(cfg.ui.image_max_height, 20);
    assert_eq!(cfg.ui.images_live, 8);
    assert!(cfg.ui.image_thumbnails);
    assert!(cfg.ui.image_show_path);
    assert!(cfg.ui.image_halfblocks);
}

#[test]
fn default_route_uses_known_providers() {
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "provider": { "default": "bubna/gemini-3.8-flash" },
        "providers": { "bubna": { "base_url": "https://x/v1" } }
    }))
    .unwrap();
    let route = cfg.default_route().unwrap();
    assert_eq!(route.provider, "bubna");
    assert_eq!(route.model, "gemini-3.8-flash");
}

#[test]
fn ups_serde_and_clamping() {
    let fixed: Ups = serde_json::from_str("10").unwrap();
    assert_eq!(fixed, Ups::Fixed(10));
    assert_eq!(fixed.frame_interval(None), Some(Duration::from_millis(100)));

    let dyn_val: Ups = serde_json::from_str("\"dynamic\"").unwrap();
    assert_eq!(dyn_val, Ups::Dynamic);
    assert_eq!(dyn_val.frame_interval(Some(60)), None);

    let auto_val: Ups = serde_json::from_str("\"auto\"").unwrap();
    assert_eq!(auto_val, Ups::Auto);
    assert_eq!(
        auto_val.frame_interval(None),
        Some(Duration::from_millis(100))
    );
    assert_eq!(
        auto_val.frame_interval(Some(60)),
        Some(Duration::from_millis(16))
    );

    // Clamping tests
    assert_eq!(
        Ups::Fixed(0).frame_interval(None),
        Some(Duration::from_millis(1000))
    );
    assert_eq!(
        Ups::Fixed(300).frame_interval(None),
        Some(Duration::from_millis(4))
    );
    assert_eq!(
        Ups::Auto.frame_interval(Some(0)),
        Some(Duration::from_millis(1000))
    );
    assert_eq!(
        Ups::Auto.frame_interval(Some(300)),
        Some(Duration::from_millis(4))
    );

    // Symmetric serialization
    assert_eq!(serde_json::to_string(&Ups::Fixed(10)).unwrap(), "10");
    assert_eq!(serde_json::to_string(&Ups::Dynamic).unwrap(), "\"dynamic\"");
    assert_eq!(serde_json::to_string(&Ups::Auto).unwrap(), "\"auto\"");
}

#[test]
fn animation_mode_serde_and_ticks() {
    // `smooth` is the default both for a missing key and a missing table.
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.ui.animation, AnimationMode::Smooth);
    assert_eq!(AnimationMode::default(), AnimationMode::Smooth);

    for (raw, want, tick, fast) in [
        ("smooth", AnimationMode::Smooth, 66, 16),
        ("balanced", AnimationMode::Balanced, 100, 33),
        ("eco", AnimationMode::Eco, 240, 70),
    ] {
        let cfg: Config =
            serde_json::from_str(&format!("{{\"ui\": {{\"animation\": \"{raw}\"}}}}")).unwrap();
        assert_eq!(cfg.ui.animation, want);
        assert_eq!(want.as_str(), raw);
        assert_eq!(AnimationMode::parse(raw), Some(want));
        assert_eq!(want.tick_ms(), tick);
        assert_eq!(want.fast_tick_ms(), fast);
        assert_eq!(serde_json::to_string(&want).unwrap(), format!("\"{raw}\""));
    }

    assert_eq!(AnimationMode::parse("wobbly"), None);
    assert!(serde_json::from_str::<AnimationMode>("\"wobbly\"").is_err());
}

#[test]
fn zdr_mode_serde() {
    // `session` is the default both for a missing key and a missing table.
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.zdr, ZdrMode::Session);
    assert_eq!(ZdrMode::default(), ZdrMode::Session);

    for (raw, want) in [
        ("always", ZdrMode::Always),
        ("session", ZdrMode::Session),
        ("off", ZdrMode::Off),
    ] {
        let cfg: Config = serde_json::from_str(&format!("{{\"zdr\": \"{raw}\"}}")).unwrap();
        assert_eq!(cfg.zdr, want);
        assert_eq!(serde_json::to_string(&want).unwrap(), format!("\"{raw}\""));
    }

    assert!(serde_json::from_str::<ZdrMode>("\"sometimes\"").is_err());
}

#[test]
fn transports_config_defaults_and_overrides() {
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.transports.claude.command, "claude");
    assert_eq!(cfg.transports.claude.max_live, 2);
    assert_eq!(cfg.transports.antigravity.command, "agy");
    assert_eq!(cfg.transports.antigravity.args, vec!["acp"]);

    let cfg: Config = serde_json::from_value(serde_json::json!({
        "transports": {
            "claude": { "command": "/opt/bin/claude", "max_live": 4 },
            "antigravity": { "command": "/opt/bin/agy", "args": ["acp", "--trace"] }
        }
    }))
    .unwrap();
    assert_eq!(cfg.transports.claude.command, "/opt/bin/claude");
    assert_eq!(cfg.transports.claude.max_live, 4);
    assert_eq!(cfg.transports.antigravity.command, "/opt/bin/agy");
    assert_eq!(cfg.transports.antigravity.args, vec!["acp", "--trace"]);
}
