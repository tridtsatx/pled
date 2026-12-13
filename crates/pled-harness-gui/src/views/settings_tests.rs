use std::collections::BTreeMap;

use pled_harness_config::registry::{self, SettingsTab};
use pled_harness_config::toml;
use pled_harness_types::{AuthState, Config, McpServerInfo, ProviderAuthInfo};

use crate::app::theme_mode_for_config;
use crate::theme::ThemeMode;

use super::settings_logic::{
    DARK_THEME_NAME, LIGHT_THEME_NAME, PermissionRuleItem, ProviderRowAction, ResetSlot,
    RuleDecisionKind, RuleScope, SelectOptionItem, SettingControlKind, SettingsInput,
    TextCommitResult, classify_control, classify_provider_row, collect_permission_rules,
    is_setting_modified, prepare_text_commit, reset_slot, resolve_setting_lock_with,
    should_use_segmented, theme_name_for_mode,
};
use super::settings_search::{
    DynamicRowTarget, SearchableRow, coalesce_ranges, find_term_byte_ranges, rank_settings_search,
    rank_settings_search_with_input,
};

#[test]
fn search_empty_or_whitespace_returns_nothing() {
    let empty = rank_settings_search("");
    assert!(empty.hits.is_empty());
    assert_eq!(empty.tab_counts, [0; SettingsTab::ALL.len()]);

    let spaces = rank_settings_search("   \t  ");
    assert!(spaces.hits.is_empty());
    assert_eq!(spaces.tab_counts, [0; SettingsTab::ALL.len()]);
}

#[test]
fn search_ranks_exact_key_and_label_matches_above_description_mentions() {
    let result = rank_settings_search("context.compaction_threshold");
    assert!(!result.hits.is_empty());
    assert_eq!(result.hits[0].item.key(), "context.compaction_threshold");
    assert!(!result.hits[0].key_highlights.is_empty());

    let label_result = rank_settings_search("Show Thinking");
    assert!(!label_result.hits.is_empty());
    assert_eq!(label_result.hits[0].item.key(), "ui.show_thinking");
    assert!(!label_result.hits[0].label_highlights.is_empty());
}

#[test]
fn search_tracks_per_tab_counts_across_multiple_tabs() {
    let result = rank_settings_search("model");
    let total_counted: usize = result.tab_counts.iter().sum();
    assert_eq!(total_counted, result.hits.len());
    assert!(result.tab_counts[SettingsTab::Model.index()] > 0);
    assert!(result.tab_counts[SettingsTab::Context.index()] > 0);
}

#[test]
fn search_supports_multi_term_and_fuzzy_queries() {
    let multi = rank_settings_search("idle cache");
    assert!(!multi.hits.is_empty());
    assert!(
        multi
            .hits
            .iter()
            .any(|h| h.item.key() == "context.idle.mode")
    );

    let fuzzy = rank_settings_search("shwth");
    assert!(
        fuzzy
            .hits
            .iter()
            .any(|h| h.item.key() == "ui.show_thinking")
    );
    for hit in &fuzzy.hits {
        for r in &hit.label_highlights {
            assert!(hit.item.label().is_char_boundary(r.start));
            assert!(hit.item.label().is_char_boundary(r.end));
        }
        for r in &hit.key_highlights {
            assert!(hit.item.key().is_char_boundary(r.start));
            assert!(hit.item.key().is_char_boundary(r.end));
        }
    }
}

#[test]
fn search_matches_cyrillic_labels_case_insensitively_with_valid_highlights() {
    let item = SearchableRow::Dynamic(super::settings_search::DynamicRow {
        tab: SettingsTab::Appearance,
        group: "Внешний вид".to_owned(),
        label: "Настройки поиска".to_owned(),
        key: "gui.search".to_owned(),
        description: "Поиск по настройкам".to_owned(),
        target: DynamicRowTarget::Theme,
    });
    let result = super::settings_search::rank_settings_search_in(&[item], "НАСТРОЙКИ ВНЕШНИЙ");
    let hit = result
        .hits
        .first()
        .expect("a localized label and group match");
    assert_eq!(hit.label_highlights, vec![0.."Настройки".len()]);
}

#[test]
fn search_with_input_finds_dynamic_rows_and_preserves_static_ranking() {
    let input = SettingsInput {
        providers: vec![
            ProviderAuthInfo {
                id: "devin".to_owned(),
                display_name: "Devin".to_owned(),
                auth_kind: "oauth".to_owned(),
                detail: "Devin / Cognition account".to_owned(),
                recommended: false,
                state: AuthState::NotConfigured,
                accounts: Vec::new(),
                active: None,
            },
            ProviderAuthInfo {
                id: "ollama".to_owned(),
                display_name: "Ollama".to_owned(),
                auth_kind: "local".to_owned(),
                detail: "Local Ollama instance".to_owned(),
                recommended: false,
                state: AuthState::Configured,
                accounts: Vec::new(),
                active: None,
            },
        ],
        mcp_servers: vec![McpServerInfo {
            name: "github-mcp".to_owned(),
            status: "connected".to_owned(),
            tools: 12,
            prompts: 0,
            resources: 0,
            prompt_names: Vec::new(),
            error: None,
        }],
        ..SettingsInput::default()
    };

    // Querying "Dev" must find the dynamic Devin provider row under Providers.
    let dev_hits = rank_settings_search_with_input(&input, "Dev");
    let devin_hit = dev_hits
        .hits
        .iter()
        .find(|h| {
            h.dynamic_row()
                .is_some_and(|d| d.target == DynamicRowTarget::Provider("devin".to_owned()))
        })
        .expect("Devin provider must match query 'Dev'");
    assert_eq!(devin_hit.tab(), SettingsTab::Providers);
    assert!(!devin_hit.label_highlights.is_empty());
    assert!(dev_hits.tab_counts[SettingsTab::Providers.index()] > 0);

    // Matching by provider detail ("cognition") also finds Devin.
    let detail_hits = rank_settings_search_with_input(&input, "cognition");
    assert!(detail_hits.hits.iter().any(|h| {
        h.dynamic_row()
            .is_some_and(|d| d.target == DynamicRowTarget::Provider("devin".to_owned()))
    }));

    // Dynamic MCP server and built-in Frontier profile are also indexed.
    let mcp_hits = rank_settings_search_with_input(&input, "github-mcp");
    assert!(mcp_hits.hits.iter().any(|h| {
        h.tab() == SettingsTab::Tools
            && h.dynamic_row()
                .is_some_and(|d| d.target == DynamicRowTarget::McpServer("github-mcp".to_owned()))
    }));

    let profile_hits = rank_settings_search_with_input(&input, "frontier");
    assert!(profile_hits.hits.iter().any(|h| {
        h.tab() == SettingsTab::Model
            && h.dynamic_row()
                .is_some_and(|d| d.target == DynamicRowTarget::Profile("frontier".to_owned()))
    }));

    // Static ranking remains unchanged when dynamic rows are included.
    let static_only = rank_settings_search("context.compaction_threshold");
    let with_dyn = rank_settings_search_with_input(&input, "context.compaction_threshold");
    assert_eq!(static_only.hits[0].item.key(), with_dyn.hits[0].item.key());
    assert_eq!(static_only.hits[0].score, with_dyn.hits[0].score);
}

#[test]
fn provider_row_classification_hides_auth_for_local_and_flips_on_signout() {
    let make = |id: &str, auth_kind: &str, state: AuthState| ProviderAuthInfo {
        id: id.to_owned(),
        display_name: id.to_owned(),
        auth_kind: auth_kind.to_owned(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    };

    assert_eq!(
        classify_provider_row(&make("ollama", "local", AuthState::Configured)),
        ProviderRowAction::LocalNoSignIn
    );
    assert_eq!(
        classify_provider_row(&make("lmstudio", "local", AuthState::Configured)),
        ProviderRowAction::LocalNoSignIn
    );
    assert_eq!(
        classify_provider_row(&make("openai", "oauth", AuthState::Configured)),
        ProviderRowAction::SignedIn
    );
    assert_eq!(
        classify_provider_row(&make("openai", "oauth", AuthState::NotConfigured)),
        ProviderRowAction::SignedOut
    );
    assert_eq!(
        classify_provider_row(&make(
            "devin",
            "oauth",
            AuthState::NeedsAttention {
                reason: "expired".to_owned()
            }
        )),
        ProviderRowAction::SignedOut
    );
}

#[test]
fn term_highlight_ranges_coalesce_overlapping_and_adjacent_spans() {
    assert_eq!(coalesce_ranges(vec![4..7, 0..3, 2..5, 7..9]), vec![0..9]);
    assert_eq!(coalesce_ranges(vec![3..3, 1..2]), vec![1..2]);

    let ranges = find_term_byte_ranges("Context Compaction Context", "context");
    assert_eq!(ranges, vec![0..7, 19..26]);
}

#[test]
fn control_classification_matches_setting_kind_and_locks() {
    let bool_entry = registry::find_entry("ui.show_thinking").expect("known entry");
    assert_eq!(
        classify_control(bool_entry, None, None),
        SettingControlKind::Bool
    );

    let seg_entry = registry::find_entry("ui.animation").expect("known entry");
    assert!(matches!(
        classify_control(seg_entry, None, None),
        SettingControlKind::Segmented { .. }
    ));

    let select_entry = registry::find_entry("ui.images").expect("known entry");
    assert!(matches!(
        classify_control(select_entry, None, None),
        SettingControlKind::Select { .. }
    ));

    let int_entry = registry::find_entry("exec.yield_after_secs").expect("known entry");
    assert_eq!(
        classify_control(int_entry, None, None),
        SettingControlKind::Text
    );

    let custom_options = vec![SelectOptionItem::from_raw("graphite")];
    let theme_entry = registry::find_entry("theme.name").expect("known entry");
    assert!(matches!(
        classify_control(theme_entry, None, Some(&custom_options)),
        SettingControlKind::Select { .. }
    ));

    let action_entry = registry::find_entry("mcp.servers").expect("known entry");
    assert_eq!(
        classify_control(action_entry, None, None),
        SettingControlKind::Action { command: "/mcp" }
    );

    assert_eq!(
        classify_control(bool_entry, Some("Policy locked".into()), None),
        SettingControlKind::Locked {
            reason: "Policy locked".into()
        }
    );

    assert!(should_use_segmented(&["a", "b"]));
    assert!(!should_use_segmented(&["a", "b", "c", "d", "e"]));
}

#[test]
fn lock_resolution_prefers_explicit_lock_over_env_override() {
    let entry = registry::find_entry("provider.effort").expect("known entry");
    let mut locked = BTreeMap::new();
    assert_eq!(
        resolve_setting_lock_with(entry, &locked, || true),
        Some("Overridden by PLED_EFFORT".into())
    );

    locked.insert("provider.effort".to_owned(), "Enterprise profile".into());
    assert_eq!(
        resolve_setting_lock_with(entry, &locked, || true),
        Some("Enterprise profile".into())
    );
}

#[test]
fn text_commit_validates_bounds_and_handles_empty_reset() {
    let yield_entry = registry::find_entry("exec.yield_after_secs").expect("known entry");
    assert_eq!(
        prepare_text_commit(yield_entry, "15"),
        Ok(TextCommitResult::Value(toml::Value::Integer(15)))
    );
    assert!(prepare_text_commit(yield_entry, "0").is_err());
    assert!(prepare_text_commit(yield_entry, "abc").is_err());

    let font_size = registry::find_entry("font.size").expect("known entry");
    assert_eq!(
        prepare_text_commit(font_size, "   "),
        Ok(TextCommitResult::Reset)
    );
}

#[test]
fn modified_check_skips_actions_and_collect_rules_preserves_order() {
    let mut cfg = Config::default();
    let mcp_entry = registry::find_entry("mcp.servers").expect("known entry");
    assert!(!is_setting_modified(&cfg, mcp_entry));

    let vim_entry = registry::find_entry("ui.vim").expect("known entry");
    assert!(!is_setting_modified(&cfg, vim_entry));
    cfg.ui.vim = true;
    assert!(is_setting_modified(&cfg, vim_entry));

    cfg.permissions.allow.push("cargo test *".to_owned());
    cfg.permissions.deny.push("rm -rf /".to_owned());
    let extra = vec![PermissionRuleItem {
        kind: RuleDecisionKind::Ask,
        pattern: "git push *".to_owned(),
        scope: RuleScope::Session,
    }];
    let collected = collect_permission_rules(&cfg, &extra);
    assert_eq!(collected.len(), 3);
    assert_eq!(collected[0].kind, RuleDecisionKind::Ask);
    assert_eq!(collected[1].kind, RuleDecisionKind::Allow);
    assert_eq!(collected[2].kind, RuleDecisionKind::Deny);
}

#[test]
fn gui_search_hides_tui_only_settings_entries() {
    let tui_only_queries = [
        ("ui.color", "ui.color"),
        ("ui.ascii_only", "ui.ascii_only"),
        ("font.family", "font.family"),
        ("ui.mouse", "ui.mouse"),
        ("ui.vim", "ui.vim"),
        ("keys.double_shift", "keys.double_shift"),
        ("theme.overrides", "theme.overrides"),
    ];
    for (query, key) in tui_only_queries {
        let result = rank_settings_search(query);
        assert!(
            !result.hits.iter().any(|h| h.item.key() == key),
            "expected GUI search to exclude TUI-only entry {key}"
        );
    }

    let both = rank_settings_search("ui.show_thinking");
    assert!(both.hits.iter().any(|h| h.item.key() == "ui.show_thinking"));
}

#[test]
fn theme_switch_round_trips_config_and_appears_in_search() {
    let mut cfg = Config::default();
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Dark);
    assert_eq!(theme_name_for_mode(ThemeMode::Dark), DARK_THEME_NAME);
    assert_eq!(theme_name_for_mode(ThemeMode::Light), LIGHT_THEME_NAME);

    registry::apply_to_config(
        &mut cfg,
        "gui.theme",
        &toml::Value::String(theme_name_for_mode(ThemeMode::Light).to_owned()),
    );
    assert_eq!(cfg.gui.theme_name(), "pled-light");
    assert_eq!(
        cfg.theme.name, "graphite",
        "the terminal UI's theme is untouched"
    );
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Light);

    registry::apply_to_config(
        &mut cfg,
        "gui.theme",
        &toml::Value::String(theme_name_for_mode(ThemeMode::Dark).to_owned()),
    );
    assert_eq!(cfg.gui.theme_name(), "graphite");
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Dark);

    let result = rank_settings_search_with_input(&SettingsInput::default(), "theme");
    assert!(result.hits.iter().any(|hit| matches!(
        &hit.item,
        SearchableRow::Dynamic(row)
            if row.tab == SettingsTab::Appearance && row.target == DynamicRowTarget::Theme
    )));
}

#[test]
fn the_model_picker_view_is_searchable_in_appearance() {
    let result = rank_settings_search_with_input(&SettingsInput::default(), "model picker");
    assert!(result.hits.iter().any(|hit| matches!(
        &hit.item,
        SearchableRow::Dynamic(row)
            if row.tab == SettingsTab::Appearance
                && row.target == DynamicRowTarget::ModelPickerView
    )));
}

#[test]
fn switch_rows_never_have_a_reset_slot() {
    assert_eq!(
        reset_slot(&SettingControlKind::Bool, false),
        ResetSlot::Absent
    );
    assert_eq!(
        reset_slot(&SettingControlKind::Bool, true),
        ResetSlot::Absent
    );
}

#[test]
fn value_rows_keep_a_slot_whether_modified_or_not() {
    let select = SettingControlKind::Select {
        options: Vec::new(),
    };
    let seg = SettingControlKind::Segmented {
        options: Vec::new(),
    };
    for kind in [&SettingControlKind::Text, &select, &seg] {
        assert_eq!(reset_slot(kind, false), ResetSlot::Reserved);
        assert_eq!(reset_slot(kind, true), ResetSlot::Shown);
    }
}

#[test]
fn locked_and_action_rows_have_no_reset_slot() {
    let locked = SettingControlKind::Locked {
        reason: "env".into(),
    };
    let action = SettingControlKind::Action { command: "/x" };
    assert_eq!(reset_slot(&locked, true), ResetSlot::Absent);
    assert_eq!(reset_slot(&action, false), ResetSlot::Absent);
}
