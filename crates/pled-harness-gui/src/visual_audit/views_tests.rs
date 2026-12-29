//! Headless WGPU visual audit tests for full-screen views:
//! `SettingsView`, `ContextView`, `UsageView`, and `FirstRunView`.

use std::path::PathBuf;

use gpui::{AppContext, px, size};
use pled_harness_config::registry::SettingsTab;
use pled_harness_types::{
    AuthState, ContextConfig, CustomDnsServer, DailyUsagePoint, DiskCategory, DiskUsage,
    DnsCandidateStatus, DnsMode, DnsProtocol, MemoryEntryWire, MemoryKindWire, MemoryScopeWire,
    ModelTier, ModelUsageRow, NetworkStatus, ProjectUsageRow, ProviderAuthInfo,
    ProviderBalanceInfo, ProviderUsageRow, RateWindowInfo, RemoteDeviceInfo, RemoteLinkState,
    RemotePairing, RemoteStatus, ResetCredit, ResetCredits, TelemetryStatus, UpdatePhase,
    UpdateSource, UpdateStatus, UsageOverview, UsagePeriod, UsageRollup, UsageTotals,
};

use super::*;
use crate::cli_install::CliStatus;
use crate::theme::ThemeMode;
use crate::views::{
    ChunkSortOrder, ContextBreakpoint, ContextChunk, ContextChunkId, ContextSegment,
    ContextSegmentKind, ContextSnapshot, ContextView, FirstRunFolderOption, FirstRunImportSource,
    FirstRunInput, FirstRunProviderOption, FirstRunSelectedProvider, FirstRunView, SettingsInput,
    SettingsView, UsageView,
};

fn open_view<V: gpui::Render + 'static>(
    mode: ThemeMode,
    width: f32,
    height: f32,
    build: impl FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
) -> (HeadlessAppContext, gpui::AnyWindowHandle, gpui::Entity<V>) {
    let mut cx = new_headless(mode);
    let mut entity_out = None;
    let window = cx
        .open_window(size(px(width), px(height)), |window, cx| {
            let entity = cx.new(|cx| build(window, cx));
            entity_out = Some(entity.clone());
            entity
        })
        .expect("open audit window");
    let entity = entity_out.expect("view entity");
    (cx, window.into(), entity)
}

fn sample_settings_input(tab: SettingsTab, query: Option<&str>) -> SettingsInput {
    let now = chrono::Utc::now().timestamp();
    let mut config = Config::default();
    config.remote.enabled = true;
    config.telemetry.enabled = true;
    config.network.dns.custom.push(CustomDnsServer {
        name: "Office DoH".to_owned(),
        url: "https://dns.internal.example.org/dns-query".to_owned(),
        ips: vec!["192.0.2.53".to_owned(), "2001:db8::53".to_owned()],
    });
    config.providers.insert(
        "local-vllm".to_owned(),
        pled_harness_types::ProviderConfig {
            base_url: "https://vllm.engineering.example.com/v1".to_owned(),
            default_model: Some("qwen3-coder-32b".to_owned()),
            proxy: Some("socks5://127.0.0.1:1080".to_owned()),
            ..pled_harness_types::ProviderConfig::default()
        },
    );

    let providers = vec![
        ProviderAuthInfo {
            id: "openai".to_owned(),
            display_name: "OpenAI".to_owned(),
            auth_kind: "oauth".to_owned(),
            detail: "Sign in with ChatGPT or enter API key".to_owned(),
            recommended: true,
            state: AuthState::Configured,
            accounts: vec!["dev@example.com".to_owned()],
            active: Some("dev@example.com".to_owned()),
        },
        ProviderAuthInfo {
            id: "anthropic".to_owned(),
            display_name: "Anthropic".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: "Claude models via API key".to_owned(),
            recommended: true,
            state: AuthState::Configured,
            accounts: vec!["prod-key".to_owned()],
            active: Some("prod-key".to_owned()),
        },
        ProviderAuthInfo {
            id: "openrouter".to_owned(),
            display_name: "OpenRouter".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: "Unified gateway for 200+ models".to_owned(),
            recommended: false,
            state: AuthState::NeedsAttention {
                reason: "API key expired (HTTP 401 unauthorized); please rotate key".to_owned(),
            },
            accounts: vec!["default".to_owned()],
            active: Some("default".to_owned()),
        },
        ProviderAuthInfo {
            id: "deepseek".to_owned(),
            display_name: "DeepSeek".to_owned(),
            auth_kind: "api_key".to_owned(),
            detail: "DeepSeek R1 & V3 API".to_owned(),
            recommended: false,
            state: AuthState::NotConfigured,
            accounts: vec![],
            active: None,
        },
        ProviderAuthInfo {
            id: "ollama".to_owned(),
            display_name: "Ollama".to_owned(),
            auth_kind: "local".to_owned(),
            detail: "http://127.0.0.1:11434".to_owned(),
            recommended: false,
            state: AuthState::Configured,
            accounts: vec![],
            active: None,
        },
        ProviderAuthInfo {
            id: "claude-sub".to_owned(),
            display_name: "Claude Code CLI".to_owned(),
            auth_kind: "external_cli".to_owned(),
            detail: "Uses local claude binary subscription".to_owned(),
            recommended: false,
            state: AuthState::Configured,
            accounts: vec![],
            active: None,
        },
    ];

    let network_status = NetworkStatus {
        dns_mode: DnsMode::Auto,
        active: Some(DnsCandidateStatus {
            id: "cloudflare/doh".to_owned(),
            name: "Cloudflare".to_owned(),
            protocol: DnsProtocol::Doh,
            latency_ms: Some(14),
            error: None,
            intercepted: None,
        }),
        candidates: vec![
            DnsCandidateStatus {
                id: "cloudflare/doh".to_owned(),
                name: "Cloudflare".to_owned(),
                protocol: DnsProtocol::Doh,
                latency_ms: Some(14),
                error: None,
                intercepted: None,
            },
            DnsCandidateStatus {
                id: "quad9/dot".to_owned(),
                name: "Quad9".to_owned(),
                protocol: DnsProtocol::Dot,
                latency_ms: Some(28),
                error: None,
                intercepted: None,
            },
            DnsCandidateStatus {
                id: "google/doh".to_owned(),
                name: "Google".to_owned(),
                protocol: DnsProtocol::Doh,
                latency_ms: None,
                error: Some("TLS handshake timed out after 2000ms".to_owned()),
                intercepted: None,
            },
        ],
        measuring: false,
        measured_at: Some(now - 120),
        fallback_warning: None,
        http1_hosts: vec!["api.slow-gateway.example.com".to_owned()],
    };

    let remote_status = RemoteStatus {
        enabled: true,
        link: RemoteLinkState::Connected,
        relay_url: "wss://relay.pled.sh/v1".to_owned(),
        room_id: Some("room-9f4a2e1b8c".to_owned()),
        detail: None,
        devices: vec![
            RemoteDeviceInfo {
                id: "a1b2c3d4e5f60718".to_owned(),
                name: "Pixel 9 Pro (Личный телефон)".to_owned(),
                public_key: "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
                paired_at: now - 86_400 * 5,
                last_seen: Some(now - 300),
                connected: true,
            },
            RemoteDeviceInfo {
                id: "9876543210fedcba".to_owned(),
                name: "iPad Pro 13".to_owned(),
                public_key: "0123456789abcdefghijklmnopqrstuvwxyzABCDEFG".to_owned(),
                paired_at: now - 86_400 * 14,
                last_seen: Some(now - 7_200),
                connected: false,
            },
        ],
        pairing_expires_at: Some(now + 240),
        local_listen: Some("127.0.0.1:47123".to_owned()),
    };

    let remote_pairing = RemotePairing {
        relay_url: "wss://relay.pled.sh/v1".to_owned(),
        room_id: "room-9f4a2e1b8c".to_owned(),
        host_key: "hostkey12345".to_owned(),
        secret: "secret12345".to_owned(),
        expires_at: now + 240,
        code: "pled://pair/1/room-9f4a2e1b8c/ABCDEF1234567890".to_owned(),
    };

    let update_status = UpdateStatus {
        current: "1.4.2".to_owned(),
        latest: Some("1.5.0".to_owned()),
        variant: "v3".to_owned(),
        source: UpdateSource::Shell,
        can_auto: true,
        checked_at: Some(now - 1_800),
        phase: UpdatePhase::Idle,
        ..UpdateStatus::default()
    };

    let telemetry_status = TelemetryStatus {
        enabled: true,
        id: Some("pld_01J9XK8Q7M4N2P6R5T3V1W8Y0Z".to_owned()),
        page_url: Some("https://pled.sh/t/pld_01J9XK8Q7M4N2P6R5T3V1W8Y0Z".to_owned()),
        last_sent: Some((now - 3_600) as u64),
    };

    let disk_usage = DiskUsage {
        categories: vec![
            DiskCategory {
                id: "sessions".to_owned(),
                label: "Sessions".to_owned(),
                path: "/home/hadvart/.local/share/pled/sessions".to_owned(),
                bytes: 420 * 1024 * 1024,
                files: 1_248,
                reclaimable: 0,
                partial: false,
            },
            DiskCategory {
                id: "images".to_owned(),
                label: "Images".to_owned(),
                path: "/home/hadvart/.local/share/pled/images".to_owned(),
                bytes: 280 * 1024 * 1024,
                files: 312,
                reclaimable: 0,
                partial: false,
            },
            DiskCategory {
                id: "cache".to_owned(),
                label: "Cache".to_owned(),
                path: "/home/hadvart/.cache/pled".to_owned(),
                bytes: 165 * 1024 * 1024,
                files: 842,
                reclaimable: 165 * 1024 * 1024,
                partial: false,
            },
            DiskCategory {
                id: "program".to_owned(),
                label: "Program".to_owned(),
                path: "/home/hadvart/.local/bin/pled".to_owned(),
                bytes: 94 * 1024 * 1024,
                files: 4,
                reclaimable: 0,
                partial: false,
            },
            DiskCategory {
                id: "logs".to_owned(),
                label: "Logs".to_owned(),
                path: "/home/hadvart/.local/state/pled/logs".to_owned(),
                bytes: 38 * 1024 * 1024,
                files: 19,
                reclaimable: 26 * 1024 * 1024,
                partial: false,
            },
            DiskCategory {
                id: "memory".to_owned(),
                label: "Memory".to_owned(),
                path: "/home/hadvart/.local/share/pled/memory.db".to_owned(),
                bytes: 12 * 1024 * 1024,
                files: 3,
                reclaimable: 0,
                partial: false,
            },
        ],
        partial: false,
        free_bytes: Some(142 * 1024 * 1024 * 1024),
        disk_bytes: Some(512 * 1024 * 1024 * 1024),
        disk_path: "/home/hadvart/.local/share/pled".to_owned(),
        scanned_at_ms: (now as u64 - 45) * 1_000,
        ..DiskUsage::default()
    };

    SettingsInput {
        config,
        config_path_display: "/home/hadvart/.config/pled/config.toml".into(),
        initial_tab: tab,
        initial_query: query.map(str::to_owned),
        providers,
        models: vec![
            ModelRoute::new("anthropic", "claude-sonnet-4-6"),
            ModelRoute::new("openai", "gpt-5.4"),
            ModelRoute::new("openrouter", "deepseek/deepseek-r1"),
        ],
        network_status: Some(Box::new(network_status)),
        remote_status: Some(Box::new(remote_status)),
        remote_pairing: Some(Box::new(remote_pairing)),
        update_status: Some(Box::new(update_status)),
        telemetry_status: Some(Box::new(telemetry_status)),
        disk_usage: Some(Box::new(disk_usage)),
        ..SettingsInput::default()
    }
}

fn sample_memories() -> Vec<MemoryEntryWire> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    vec![
        MemoryEntryWire {
            id: "mem-1".to_owned(),
            scope: MemoryScopeWire::Project,
            kind: MemoryKindWire::Decision,
            title: "Use GPUI headless WGPU for visual audits".to_owned(),
            text: "Avoid launching real desktop windows when running automated screenshot checks; keep modules under 500 lines and check dota2/cs2 first.".to_owned(),
            tags: vec!["gui".to_owned(), "testing".to_owned()],
            pinned: true,
            created_ms: now_ms - 86_400_000 * 3,
            updated_ms: now_ms - 3_600_000,
            recall_count: 14,
            source: Some("session:audit-1".to_owned()),
        },
        MemoryEntryWire {
            id: "mem-2".to_owned(),
            scope: MemoryScopeWire::Global,
            kind: MemoryKindWire::Preference,
            title: "Предпочитать кириллицу в русской локали без обрезания".to_owned(),
            text: "Все заголовки, бейджи и кнопки должны корректно переноситься при ширине окна 480px и не перекрывать соседние элементы управления.".to_owned(),
            tags: vec!["i18n".to_owned(), "ru".to_owned(), "layout".to_owned()],
            pinned: false,
            created_ms: now_ms - 86_400_000 * 7,
            updated_ms: now_ms - 7_200_000,
            recall_count: 6,
            source: None,
        },
        MemoryEntryWire {
            id: "mem-3".to_owned(),
            scope: MemoryScopeWire::Project,
            kind: MemoryKindWire::Gotcha,
            title: "Never call unwrap() outside tests".to_owned(),
            text: "Workspace clippy lints forbid unwrap()/expect() in production GUI modules.".to_owned(),
            tags: vec!["lint".to_owned()],
            pinned: false,
            created_ms: now_ms - 86_400_000 * 10,
            updated_ms: now_ms - 86_400_000,
            recall_count: 23,
            source: None,
        },
    ]
}

fn sample_context_snapshot(over_threshold: bool) -> ContextSnapshot {
    let used = if over_threshold { 184_000 } else { 112_400 };
    let window = 200_000;
    let segments = vec![
        ContextSegment::new("sys", ContextSegmentKind::System, "System prompt", 9_800)
            .cached_tokens(9_800),
        ContextSegment::new("tools", ContextSegmentKind::Tools, "Tool schemas", 14_200)
            .cached_tokens(14_200),
        ContextSegment::new(
            "files",
            ContextSegmentKind::Files,
            "AGENTS.md & attached files",
            18_600,
        )
        .cached_tokens(12_000),
        ContextSegment::new("user", ContextSegmentKind::User, "User turns", 8_400),
        ContextSegment::new(
            "assistant",
            ContextSegmentKind::Assistant,
            "Assistant replies",
            22_100,
        ),
        ContextSegment::new(
            "tool_out",
            ContextSegmentKind::ToolOutputs,
            "Tool outputs",
            if over_threshold { 104_500 } else { 32_900 },
        )
        .marked_prune_tokens(24_800),
        ContextSegment::new(
            "agent",
            ContextSegmentKind::Agent,
            "Subagent reports",
            6_400,
        ),
    ];
    let breakpoints = vec![
        ContextBreakpoint {
            id: "bp1".into(),
            label: "Cache breakpoint 1".into(),
            note: Some("36K cached".into()),
            at_tokens: 36_000,
        },
        ContextBreakpoint {
            id: "bp2".into(),
            label: "Cache breakpoint 2".into(),
            note: Some("74K cached".into()),
            at_tokens: 74_000,
        },
    ];
    let chunks = vec![
        ContextChunk {
            id: ContextChunkId::from("sys"),
            order: 0,
            kind: ContextSegmentKind::System,
            label: "System prompt & workspace instructions (AGENTS.md)".into(),
            note: Some("Pinned automatically".into()),
            tokens: 9_800,
            cached: true,
            prune_mark: None,
        },
        ContextChunk {
            id: ContextChunkId::from("tool_out_1"),
            order: 1,
            kind: ContextSegmentKind::ToolOutputs,
            label: "cargo test -p pled-harness-gui --lib visual_audit::views_tests".into(),
            note: Some("Superseded by newer test run".into()),
            tokens: 16_400,
            cached: false,
            prune_mark: Some(crate::views::PruneMark {
                reason: "Old build output superseded by turn 12".into(),
                kept_by_user: false,
            }),
        },
        ContextChunk {
            id: ContextChunkId::from("files_1"),
            order: 2,
            kind: ContextSegmentKind::Files,
            label: "crates/pled-harness-gui/src/views/settings_render_very_long_filename_check.rs"
                .into(),
            note: Some("Read in full during layout review".into()),
            tokens: 12_200,
            cached: true,
            prune_mark: Some(crate::views::PruneMark {
                reason: "File modified after read".into(),
                kept_by_user: true,
            }),
        },
        ContextChunk {
            id: ContextChunkId::from("tool_out_2"),
            order: 3,
            kind: ContextSegmentKind::ToolOutputs,
            label: "grep -rn 'overflow_hidden' crates/pled-harness-gui/src/views/".into(),
            note: Some("Large search dump".into()),
            tokens: 8_400,
            cached: false,
            prune_mark: Some(crate::views::PruneMark {
                reason: "Redundant search output".into(),
                kept_by_user: false,
            }),
        },
        ContextChunk {
            id: ContextChunkId::from("assistant_1"),
            order: 4,
            kind: ContextSegmentKind::Assistant,
            label: "Turn 8 analysis: narrow header overflow & Cyrillic wrapping".into(),
            note: None,
            tokens: 5_900,
            cached: true,
            prune_mark: None,
        },
        ContextChunk {
            id: ContextChunkId::from("agent_1"),
            order: 5,
            kind: ContextSegmentKind::Agent,
            label: "Subagent report: audit-overlays screenshot inspection".into(),
            note: Some("Completed".into()),
            tokens: 6_400,
            cached: false,
            prune_mark: None,
        },
    ];
    ContextSnapshot {
        agent_label: "Main agent (audit-views)".into(),
        model_label: "anthropic/claude-sonnet-4-6".into(),
        usage: UsageTotals {
            input: used,
            output: 9_800,
            cache_read: 58_400,
            cache_write: 6_200,
            turns: 14,
            context_tokens: used as u32,
            context_window: Some(window),
            cost_usd: Some(1.84),
            unpriced_requests: 0,
            ..UsageTotals::default()
        },
        window_tokens: Some(window),
        context_config: ContextConfig::default(),
        compact_ceiling: 0.85,
        segments,
        breakpoints,
        chunks,
        pruned_earlier_note: Some("12,400 tokens pruned from earlier turns".into()),
        cache_rewrite_estimate_tokens: Some(18_200),
    }
}

fn sample_usage_overview() -> UsageOverview {
    let now = chrono::Utc::now().timestamp();
    let today = chrono::Local::now().date_naive();
    let totals = UsageRollup {
        input_tokens: 14_820_000,
        output_tokens: 1_612_000,
        reasoning_tokens: 448_000,
        cache_read_tokens: 11_350_000,
        cache_write_tokens: 920_000,
        requests: 486,
        unpriced_requests: 5,
        cost_usd: Some(14.20),
        estimated_api_cost_usd: Some(128.40),
        cache_savings_usd: Some(64.15),
    };
    let providers = vec![
        ProviderUsageRow {
            provider: "qwen-sub".to_owned(),
            display_name: "Qwen Token Plan (intl)".to_owned(),
            auth_kind: "oauth".to_owned(),
            signed_in: true,
            rate_windows: vec![
                RateWindowInfo {
                    id: "five_hour".to_owned(),
                    utilization: 0.64,
                    resets_at: Some(now + 2 * 3600 + 18 * 60),
                },
                RateWindowInfo {
                    id: "seven_day".to_owned(),
                    utilization: 0.88,
                    resets_at: Some(now + 86_400 * 2 + 5 * 3600),
                },
            ],
            balance: None,
            reset_credits: Some(ResetCredits {
                provider: "qwen-sub".to_owned(),
                supported: true,
                available: 2,
                credits: vec![
                    ResetCredit {
                        id: "cr-1".to_owned(),
                        expires_at: Some(now + 86_400 * 12),
                    },
                    ResetCredit {
                        id: "cr-2".to_owned(),
                        expires_at: Some(now + 86_400 * 28),
                    },
                ],
            }),
            quota_error: None,
            local: UsageRollup {
                input_tokens: 8_100_000,
                output_tokens: 910_000,
                reasoning_tokens: 280_000,
                cache_read_tokens: 6_400_000,
                cache_write_tokens: 400_000,
                requests: 215,
                unpriced_requests: 0,
                cost_usd: None,
                estimated_api_cost_usd: Some(86.20),
                cache_savings_usd: Some(41.10),
            },
        },
        ProviderUsageRow {
            provider: "openrouter".to_owned(),
            display_name: "OpenRouter".to_owned(),
            auth_kind: "api_key".to_owned(),
            signed_in: true,
            rate_windows: vec![],
            balance: Some(ProviderBalanceInfo {
                currency: "USD".to_owned(),
                available: Some(18.45),
                total: Some(50.00),
                used: Some(31.55),
                note: Some("Prepaid credits".to_owned()),
            }),
            reset_credits: None,
            quota_error: None,
            local: UsageRollup {
                input_tokens: 3_520_000,
                output_tokens: 382_000,
                reasoning_tokens: 118_000,
                cache_read_tokens: 2_650_000,
                cache_write_tokens: 220_000,
                requests: 149,
                unpriced_requests: 0,
                cost_usd: Some(14.20),
                estimated_api_cost_usd: None,
                cache_savings_usd: Some(12.40),
            },
        },
        ProviderUsageRow {
            provider: "claude-sub".to_owned(),
            display_name: "Claude subscription".to_owned(),
            auth_kind: "external_cli".to_owned(),
            signed_in: true,
            rate_windows: vec![RateWindowInfo {
                id: "five_hour".to_owned(),
                utilization: 0.28,
                resets_at: Some(now + 3600 * 3),
            }],
            balance: None,
            reset_credits: None,
            quota_error: Some("Rate limit header missing from last response".to_owned()),
            local: UsageRollup {
                input_tokens: 2_900_000,
                output_tokens: 280_000,
                reasoning_tokens: 50_000,
                cache_read_tokens: 2_300_000,
                cache_write_tokens: 300_000,
                requests: 117,
                unpriced_requests: 0,
                cost_usd: None,
                estimated_api_cost_usd: Some(42.20),
                cache_savings_usd: Some(10.65),
            },
        },
        ProviderUsageRow {
            provider: "devin".to_owned(),
            display_name: "Devin".to_owned(),
            auth_kind: "oauth".to_owned(),
            signed_in: true,
            rate_windows: vec![],
            balance: None,
            reset_credits: None,
            quota_error: None,
            local: UsageRollup {
                input_tokens: 300_000,
                output_tokens: 40_000,
                requests: 5,
                unpriced_requests: 5,
                ..UsageRollup::default()
            },
        },
    ];
    let daily: Vec<DailyUsagePoint> = (0..14)
        .map(|i| DailyUsagePoint {
            day: (today - chrono::Duration::days(13 - i))
                .format("%Y-%m-%d")
                .to_string(),
            totals: UsageRollup {
                input_tokens: 180_000 + (i as u64 * 45_000),
                output_tokens: 24_000 + (i as u64 * 5_000),
                reasoning_tokens: 8_000,
                cache_read_tokens: 140_000,
                cache_write_tokens: 20_000,
                requests: 18 + (i as u64 % 7) * 5,
                unpriced_requests: 0,
                cost_usd: None,
                estimated_api_cost_usd: Some(2.40 + ((i * 37 % 10) as f64) * 1.15),
                cache_savings_usd: Some(0.9),
            },
        })
        .collect();
    let heatmap_daily: Vec<DailyUsagePoint> = (0..220)
        .filter_map(|i| {
            let bucket = (i * 17 + (i % 7) * 3) % 11;
            if bucket < 2 {
                return None;
            }
            let scale = (bucket - 1) as u64;
            let date = today - chrono::Duration::days(219 - i);
            Some(DailyUsagePoint {
                day: date.format("%Y-%m-%d").to_string(),
                totals: UsageRollup {
                    input_tokens: scale * 220_000,
                    output_tokens: scale * 28_000,
                    requests: scale * 6,
                    estimated_api_cost_usd: Some(scale as f64 * 1.85),
                    ..UsageRollup::default()
                },
            })
        })
        .collect();
    let models = vec![
        ModelUsageRow {
            route: "claude-sub/claude-sonnet-4-6".to_owned(),
            provider: "claude-sub".to_owned(),
            model: "claude-sonnet-4-6".to_owned(),
            totals: UsageRollup {
                input_tokens: 2_900_000,
                output_tokens: 280_000,
                cache_read_tokens: 2_300_000,
                cache_write_tokens: 300_000,
                requests: 117,
                estimated_api_cost_usd: Some(42.20),
                cache_savings_usd: Some(10.65),
                ..UsageRollup::default()
            },
        },
        ModelUsageRow {
            route: "qwen-sub/qwen3.5-plus".to_owned(),
            provider: "qwen-sub".to_owned(),
            model: "qwen3.5-plus".to_owned(),
            totals: UsageRollup {
                input_tokens: 8_100_000,
                output_tokens: 910_000,
                reasoning_tokens: 280_000,
                cache_read_tokens: 6_400_000,
                cache_write_tokens: 400_000,
                requests: 215,
                estimated_api_cost_usd: Some(86.20),
                cache_savings_usd: Some(41.10),
                ..UsageRollup::default()
            },
        },
        ModelUsageRow {
            route: "devin/swe-2-1".to_owned(),
            provider: "devin".to_owned(),
            model: "swe-2-1".to_owned(),
            totals: UsageRollup {
                input_tokens: 300_000,
                output_tokens: 40_000,
                requests: 5,
                unpriced_requests: 5,
                ..UsageRollup::default()
            },
        },
    ];
    let projects = vec![
        ProjectUsageRow {
            cwd: "/home/hadvart/Documents/zed/codeapp".to_owned(),
            sessions: 18,
            totals: totals.clone(),
        },
        ProjectUsageRow {
            cwd: "/home/hadvart/Documents/very-long-workspace-name-for-truncation-testing/nested/service".to_owned(),
            sessions: 5,
            totals: UsageRollup {
                input_tokens: 1_420_000,
                output_tokens: 158_000,
                reasoning_tokens: 42_000,
                cache_read_tokens: 980_000,
                cache_write_tokens: 45_000,
                requests: 34,
                estimated_api_cost_usd: Some(14.80),
                ..UsageRollup::default()
            },
        },
    ];
    UsageOverview {
        period: UsagePeriod::Days30,
        generated_at_ms: (now as u64 - 90) * 1_000,
        totals,
        providers,
        projects,
        models,
        daily,
        heatmap_daily,
    }
}

fn sample_first_run_input(ready: bool) -> FirstRunInput {
    let mut input = FirstRunInput {
        provider_options: FirstRunProviderOption::defaults(),
        more_provider_options: vec![
            FirstRunProviderOption {
                id: "anthropic".to_owned(),
                display_name: "Anthropic".into(),
                label: "Anthropic (API key)".into(),
                auth_kind: "api_key".to_owned(),
                is_custom_endpoint: false,
            },
            FirstRunProviderOption {
                id: "deepseek".to_owned(),
                display_name: "DeepSeek".into(),
                label: "DeepSeek (API key)".into(),
                auth_kind: "api_key".to_owned(),
                is_custom_endpoint: false,
            },
        ],
        external_cli_providers: vec![ProviderAuthInfo {
            id: "claude-sub".to_owned(),
            display_name: "Claude Code CLI".to_owned(),
            auth_kind: "external_cli".to_owned(),
            detail: "Signed in locally".to_owned(),
            recommended: false,
            state: AuthState::Configured,
            accounts: vec![],
            active: None,
        }],
        selected_provider: None,
        folder_options: vec![
            FirstRunFolderOption::new("/home/hadvart/Documents/zed/codeapp", true).branch("dev"),
            FirstRunFolderOption::new(
                "/home/hadvart/Documents/experiments/very-long-project-folder-name-check",
                true,
            )
            .branch("feat/visual-audit"),
        ],
        selected_folder: None,
        import_sources: vec![FirstRunImportSource {
            id: "claude".to_owned(),
            name: "Claude Code".into(),
            summary: "2 MCP servers · 4 rules · instructions".into(),
            imported: false,
        }],
        remote: false,
        telemetry_status: Some(Box::new(TelemetryStatus {
            enabled: true,
            id: Some("pld_01J9XK8Q7M4N2P6R5T3V1W8Y0Z".to_owned()),
            page_url: Some("https://pled.sh/t/pld_01J9XK8Q7M4N2P6R5T3V1W8Y0Z".to_owned()),
            last_sent: None,
        })),
        telemetry_enabled: true,
        heartbeat_enabled: true,
        beginner_mode: false,
        config_notice: Some(
            "Config migrated from legacy format; review defaults before starting.".to_owned(),
        ),
    };
    if ready {
        input.selected_provider = Some(FirstRunSelectedProvider {
            id: "openai".to_owned(),
            name: "OpenAI".into(),
            available_models: Some(14),
        });
        input.selected_folder = Some(PathBuf::from("/home/hadvart/Documents/zed/codeapp"));
        input.config_notice = None;
    }
    input
}

fn save_settings(
    name: &str,
    mode: ThemeMode,
    width: f32,
    height: f32,
    tab: SettingsTab,
    query: Option<&str>,
    setup: impl FnOnce(&mut SettingsView, &mut gpui::Window, &mut gpui::Context<SettingsView>),
) {
    let (mut cx, window, view) = open_view(mode, width, height, |window, cx| {
        let mut input = sample_settings_input(tab, query);
        input.config.gui.theme =
            Some(crate::views::settings_logic::theme_name_for_mode(mode).to_owned());
        SettingsView::new(input, window, cx)
    });
    step_and_draw(&mut cx, window, 16);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |this, cx| setup(this, window, cx));
    })
    .expect("setup settings");
    step_and_draw(&mut cx, window, 32);
    draw_and_save_in(&mut cx, window, "views", name);
}

#[test]
#[ignore]
fn audit_settings_views() {
    // Appearance / Theme picker
    save_settings(
        "settings_appearance_dark",
        ThemeMode::Dark,
        1180.0,
        860.0,
        SettingsTab::Appearance,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_appearance_light",
        ThemeMode::Light,
        1180.0,
        860.0,
        SettingsTab::Appearance,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_appearance_narrow_480",
        ThemeMode::Dark,
        480.0,
        860.0,
        SettingsTab::Appearance,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_appearance_ru",
            ThemeMode::Dark,
            1180.0,
            860.0,
            SettingsTab::Appearance,
            None,
            |_, _, _| {},
        );
    }

    // Model / Profiles
    save_settings(
        "settings_model_profiles_dark",
        ThemeMode::Dark,
        1180.0,
        920.0,
        SettingsTab::Model,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_model_profiles_editing_dark",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        SettingsTab::Model,
        None,
        |v, _, cx| {
            v.open_profile_editor(ModelTier::Standard, cx);
        },
    );
    save_settings(
        "settings_model_profiles_narrow_480",
        ThemeMode::Dark,
        480.0,
        920.0,
        SettingsTab::Model,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_model_profiles_ru",
            ThemeMode::Dark,
            1180.0,
            920.0,
            SettingsTab::Model,
            None,
            |_, _, _| {},
        );
    }

    // Providers + auth, overrides, custom provider form, share setup
    save_settings(
        "settings_providers_dark",
        ThemeMode::Dark,
        1180.0,
        960.0,
        SettingsTab::Providers,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_providers_light",
        ThemeMode::Light,
        1180.0,
        960.0,
        SettingsTab::Providers,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_providers_narrow_480",
        ThemeMode::Dark,
        480.0,
        960.0,
        SettingsTab::Providers,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_providers_api_key_dark",
        ThemeMode::Dark,
        1180.0,
        960.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_api_key("openrouter", "OpenRouter", w, cx);
        },
    );
    save_settings(
        "settings_providers_api_key_narrow_480",
        ThemeMode::Dark,
        480.0,
        960.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_api_key("openrouter", "OpenRouter", w, cx);
        },
    );
    save_settings(
        "settings_providers_custom_form_dark",
        ThemeMode::Dark,
        1180.0,
        1040.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_custom_provider(None, w, cx);
        },
    );
    save_settings(
        "settings_providers_overrides_dark",
        ThemeMode::Dark,
        1180.0,
        980.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_provider_overrides("anthropic", w, cx);
        },
    );
    save_settings(
        "settings_providers_overrides_narrow_480",
        ThemeMode::Dark,
        480.0,
        980.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_provider_overrides("anthropic", w, cx);
        },
    );
    save_settings(
        "settings_providers_share_setup_dark",
        ThemeMode::Dark,
        1180.0,
        980.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_share_setup(w, cx);
        },
    );
    save_settings(
        "settings_providers_share_setup_narrow_480",
        ThemeMode::Dark,
        480.0,
        980.0,
        SettingsTab::Providers,
        None,
        |v, w, cx| {
            v.audit_open_share_setup(w, cx);
        },
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_providers_ru",
            ThemeMode::Dark,
            1180.0,
            960.0,
            SettingsTab::Providers,
            None,
            |_, _, _| {},
        );
        save_settings(
            "settings_providers_custom_form_ru",
            ThemeMode::Dark,
            1180.0,
            1040.0,
            SettingsTab::Providers,
            None,
            |v, w, cx| {
                v.audit_open_custom_provider(None, w, cx);
            },
        );
        save_settings(
            "settings_providers_share_setup_ru",
            ThemeMode::Dark,
            1180.0,
            980.0,
            SettingsTab::Providers,
            None,
            |v, w, cx| {
                v.audit_open_share_setup(w, cx);
            },
        );
    }

    // Network / proxy
    save_settings(
        "settings_network_dark",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        SettingsTab::Network,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_network_light",
        ThemeMode::Light,
        1180.0,
        1080.0,
        SettingsTab::Network,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_network_narrow_480",
        ThemeMode::Dark,
        480.0,
        1080.0,
        SettingsTab::Network,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_network_ru",
            ThemeMode::Dark,
            1180.0,
            1080.0,
            SettingsTab::Network,
            None,
            |_, _, _| {},
        );
    }

    // Privacy
    save_settings(
        "settings_privacy_dark",
        ThemeMode::Dark,
        1180.0,
        960.0,
        SettingsTab::Privacy,
        None,
        |v, _, cx| {
            v.audit_set_privacy_what_open(true, cx);
        },
    );
    save_settings(
        "settings_privacy_narrow_480",
        ThemeMode::Dark,
        480.0,
        960.0,
        SettingsTab::Privacy,
        None,
        |v, _, cx| {
            v.audit_set_privacy_what_open(true, cx);
        },
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_privacy_ru",
            ThemeMode::Dark,
            1180.0,
            960.0,
            SettingsTab::Privacy,
            None,
            |v, _, cx| {
                v.audit_set_privacy_what_open(true, cx);
            },
        );
    }

    // Memory
    save_settings(
        "settings_memory_dark",
        ThemeMode::Dark,
        1180.0,
        920.0,
        SettingsTab::Appearance,
        None,
        |v, w, cx| {
            v.open_memory_section(w, cx);
            v.memory_view()
                .update(cx, |m, cx| m.set_entries(sample_memories(), cx));
        },
    );
    save_settings(
        "settings_memory_narrow_480",
        ThemeMode::Dark,
        480.0,
        920.0,
        SettingsTab::Appearance,
        None,
        |v, w, cx| {
            v.open_memory_section(w, cx);
            v.memory_view()
                .update(cx, |m, cx| m.set_entries(sample_memories(), cx));
        },
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_memory_ru",
            ThemeMode::Dark,
            1180.0,
            920.0,
            SettingsTab::Appearance,
            None,
            |v, w, cx| {
                v.open_memory_section(w, cx);
                v.memory_view()
                    .update(cx, |m, cx| m.set_entries(sample_memories(), cx));
            },
        );
    }

    // Disk
    save_settings(
        "settings_disk_dark",
        ThemeMode::Dark,
        1180.0,
        980.0,
        SettingsTab::Disk,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_disk_light",
        ThemeMode::Light,
        1180.0,
        980.0,
        SettingsTab::Disk,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_disk_narrow_480",
        ThemeMode::Dark,
        480.0,
        1080.0,
        SettingsTab::Disk,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_disk_ru",
            ThemeMode::Dark,
            1180.0,
            980.0,
            SettingsTab::Disk,
            None,
            |_, _, _| {},
        );
    }

    // Remote
    save_settings(
        "settings_remote_dark",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        SettingsTab::Remote,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_remote_narrow_480",
        ThemeMode::Dark,
        480.0,
        1080.0,
        SettingsTab::Remote,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_remote_ru",
            ThemeMode::Dark,
            1180.0,
            1080.0,
            SettingsTab::Remote,
            None,
            |_, _, _| {},
        );
    }

    // CLI (Shell tab with mocked bundle CLI card)
    let cli_setup =
        |v: &mut SettingsView, _w: &mut gpui::Window, cx: &mut gpui::Context<SettingsView>| {
            v.audit_set_cli_mock(
                PathBuf::from("/Applications/Pled.app/Contents/MacOS/pled"),
                CliStatus::Missing,
                true,
                true,
                Some(pled_harness_i18n::t!("settings-cli-err-admin-required")),
                cx,
            );
            v.audit_scroll_main_to(-10_000.0, cx);
        };
    save_settings(
        "settings_cli_dark",
        ThemeMode::Dark,
        1180.0,
        920.0,
        SettingsTab::Shell,
        None,
        cli_setup,
    );
    save_settings(
        "settings_cli_narrow_480",
        ThemeMode::Dark,
        480.0,
        920.0,
        SettingsTab::Shell,
        None,
        cli_setup,
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_cli_ru",
            ThemeMode::Dark,
            1180.0,
            920.0,
            SettingsTab::Shell,
            None,
            cli_setup,
        );
    }

    // Updates
    save_settings(
        "settings_updates_dark",
        ThemeMode::Dark,
        1180.0,
        820.0,
        SettingsTab::Updates,
        None,
        |_, _, _| {},
    );
    save_settings(
        "settings_updates_narrow_480",
        ThemeMode::Dark,
        480.0,
        820.0,
        SettingsTab::Updates,
        None,
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_updates_ru",
            ThemeMode::Dark,
            1180.0,
            820.0,
            SettingsTab::Updates,
            None,
            |_, _, _| {},
        );
    }

    // Search-filtered results
    save_settings(
        "settings_search_dark",
        ThemeMode::Dark,
        1180.0,
        860.0,
        SettingsTab::Appearance,
        Some("context."),
        |_, _, _| {},
    );
    save_settings(
        "settings_search_light",
        ThemeMode::Light,
        1180.0,
        860.0,
        SettingsTab::Appearance,
        Some("theme"),
        |_, _, _| {},
    );
    save_settings(
        "settings_search_narrow_480",
        ThemeMode::Dark,
        480.0,
        860.0,
        SettingsTab::Appearance,
        Some("context."),
        |_, _, _| {},
    );
    save_settings(
        "settings_search_empty_dark",
        ThemeMode::Dark,
        1180.0,
        640.0,
        SettingsTab::Appearance,
        Some("zzzz_no_match_query"),
        |_, _, _| {},
    );
    {
        let _ru = LocaleGuard::set("ru");
        save_settings(
            "settings_search_ru",
            ThemeMode::Dark,
            1180.0,
            860.0,
            SettingsTab::Appearance,
            Some("тема"),
            |_, _, _| {},
        );
    }
}

#[test]
#[ignore]
fn audit_context_views() {
    let cases = [
        (
            "context_dark",
            ThemeMode::Dark,
            1180.0,
            920.0,
            false,
            ChunkSortOrder::Conversation,
            false,
        ),
        (
            "context_light",
            ThemeMode::Light,
            1180.0,
            920.0,
            false,
            ChunkSortOrder::Conversation,
            false,
        ),
        (
            "context_narrow_480",
            ThemeMode::Dark,
            480.0,
            980.0,
            false,
            ChunkSortOrder::Conversation,
            false,
        ),
        (
            "context_ru",
            ThemeMode::Dark,
            1180.0,
            920.0,
            false,
            ChunkSortOrder::Conversation,
            true,
        ),
        (
            "context_narrow_480_ru",
            ThemeMode::Dark,
            480.0,
            980.0,
            false,
            ChunkSortOrder::Conversation,
            true,
        ),
        (
            "context_sorted_marked_dark",
            ThemeMode::Dark,
            1180.0,
            920.0,
            false,
            ChunkSortOrder::MarkedFirst,
            false,
        ),
        (
            "context_over_threshold_dark",
            ThemeMode::Dark,
            1180.0,
            920.0,
            true,
            ChunkSortOrder::SizeDesc,
            false,
        ),
    ];
    for (name, mode, w, h, over, sort, ru) in cases {
        let _guard = ru.then(|| LocaleGuard::set("ru"));
        let (mut cx, window, view) = open_view(mode, w, h, |window, cx| {
            ContextView::new(sample_context_snapshot(over), window, cx)
        });
        cx.update_window(window, |_, _, cx| {
            view.update(cx, |this, cx| this.set_sort_order(sort, cx));
        })
        .expect("set sort");
        // Two draws so prepainted bar width callback updates segment layout.
        step_and_draw(&mut cx, window, 48);
        draw_and_save_in(&mut cx, window, "views", name);
    }
}

#[test]
#[ignore]
fn audit_usage_views() {
    let cases = [
        ("usage_dark", ThemeMode::Dark, 1180.0, 1480.0, false),
        ("usage_light", ThemeMode::Light, 1180.0, 1480.0, false),
        ("usage_narrow_480", ThemeMode::Dark, 480.0, 1680.0, false),
        ("usage_ru", ThemeMode::Dark, 1180.0, 1480.0, true),
        ("usage_narrow_480_ru", ThemeMode::Dark, 480.0, 1680.0, true),
    ];
    for (name, mode, w, h, ru) in cases {
        let _guard = ru.then(|| LocaleGuard::set("ru"));
        let (mut cx, window, _view) = open_view(mode, w, h, |window, cx| {
            UsageView::with_overview(sample_usage_overview(), window, cx)
        });
        draw_and_save_in(&mut cx, window, "views", name);
    }

    // Error + loading empty state
    let (mut cx, window, view) = open_view(ThemeMode::Dark, 1180.0, 640.0, |window, cx| {
        UsageView::new(UsagePeriod::Days30, window, cx)
    });
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |this, cx| {
            this.set_error(
                Some("Failed to refresh provider quotas: daemon timeout after 5000ms (check network proxy settings)".to_owned()),
                cx,
            );
        });
    })
    .expect("set usage error");
    draw_and_save_in(&mut cx, window, "views", "usage_error_empty_dark");
}

#[test]
#[ignore]
fn audit_first_run_views() {
    let save_fr = |name: &str,
                   mode: ThemeMode,
                   w: f32,
                   h: f32,
                   ready: bool,
                   ru: bool,
                   setup: fn(
        &mut FirstRunView,
        &mut gpui::Window,
        &mut gpui::Context<FirstRunView>,
    )| {
        let _guard = ru.then(|| LocaleGuard::set("ru"));
        let (mut cx, window, view) = open_view(mode, w, h, |window, cx| {
            FirstRunView::new(sample_first_run_input(ready), window, cx)
        });
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |this, cx| setup(this, window, cx));
        })
        .expect("setup first run");
        draw_and_save_in(&mut cx, window, "views", name);
    };

    save_fr(
        "first_run_welcome_dark",
        ThemeMode::Dark,
        1180.0,
        1020.0,
        false,
        false,
        |_, _, _| {},
    );
    save_fr(
        "first_run_welcome_light",
        ThemeMode::Light,
        1180.0,
        1020.0,
        false,
        false,
        |_, _, _| {},
    );
    save_fr(
        "first_run_welcome_ru",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        false,
        true,
        |_, _, _| {},
    );
    save_fr(
        "first_run_narrow_480",
        ThemeMode::Dark,
        480.0,
        1120.0,
        false,
        false,
        |_, _, _| {},
    );

    save_fr(
        "first_run_provider_picker_dark",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        false,
        false,
        |v, _, cx| {
            v.audit_set_providers_expanded(true, cx);
            v.audit_set_provider_picker_open(true, cx);
        },
    );
    save_fr(
        "first_run_api_key_dark",
        ThemeMode::Dark,
        1180.0,
        1040.0,
        false,
        false,
        |v, w, cx| {
            v.audit_open_api_key("openrouter", "OpenRouter", w, cx);
        },
    );
    save_fr(
        "first_run_api_key_ru",
        ThemeMode::Dark,
        1180.0,
        1080.0,
        false,
        true,
        |v, w, cx| {
            v.audit_open_api_key("openrouter", "OpenRouter", w, cx);
        },
    );
    save_fr(
        "first_run_custom_dark",
        ThemeMode::Dark,
        1180.0,
        1120.0,
        false,
        false,
        |v, w, cx| {
            v.audit_open_custom_provider(w, cx);
        },
    );

    save_fr(
        "first_run_ready_dark",
        ThemeMode::Dark,
        1180.0,
        1140.0,
        true,
        false,
        |v, _, cx| {
            v.audit_set_telemetry_details_open(true, cx);
        },
    );
    save_fr(
        "first_run_ready_light",
        ThemeMode::Light,
        1180.0,
        1140.0,
        true,
        false,
        |v, _, cx| {
            v.audit_set_telemetry_details_open(true, cx);
        },
    );
    save_fr(
        "first_run_ready_ru",
        ThemeMode::Dark,
        1180.0,
        1220.0,
        true,
        true,
        |v, _, cx| {
            v.audit_set_telemetry_details_open(true, cx);
        },
    );
}
