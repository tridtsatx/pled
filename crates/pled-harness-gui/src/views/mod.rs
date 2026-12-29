//! Full-screen views: Settings, FirstRun onboarding, EmptySession, and ContextView.

pub mod beginner_gate;
pub mod context;
pub mod context_logic;
pub mod context_math;
mod context_render;
mod context_table;
pub mod empty_session;
mod empty_session_blocks;
pub mod external_cli_auth;
pub mod first_run;
mod first_run_input;
mod first_run_provider_auth;
mod first_run_provider_step;
mod first_run_steps;
mod first_run_telemetry;
pub mod network_logic;
pub mod provider_auth_logic;
mod provider_form_error;
mod provider_groups;
pub mod provider_overrides_logic;
pub mod provider_proxy;
pub mod settings;
mod settings_cli;
mod settings_disk;
pub mod settings_disk_logic;
pub mod settings_dynamic;
pub mod settings_logic;
pub mod settings_memory;
mod settings_network;
mod settings_picker_view;
mod settings_privacy;
pub mod settings_privacy_logic;
mod settings_profiles;
mod settings_profiles_view;
mod settings_provider_auth;
mod settings_provider_overrides;
mod settings_providers;
mod settings_remote;
pub mod settings_remote_logic;
mod settings_render;
mod settings_row;
pub mod settings_search;
mod settings_sections;
mod settings_sections_extra;
mod settings_share_setup;
mod settings_theme;
mod settings_theme_picker;
mod settings_update;
pub mod settings_update_logic;
pub mod usage;
mod usage_render;

#[cfg(test)]
mod audit_hooks;
#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod first_run_providers_tests;
#[cfg(test)]
mod network_logic_tests;
#[cfg(test)]
mod provider_auth_tests;
#[cfg(test)]
mod provider_groups_tests;
#[cfg(test)]
mod provider_overrides_tests;
#[cfg(test)]
mod provider_proxy_tests;
#[cfg(test)]
mod settings_profiles_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod welcome_tests;

pub use context::{CONTEXT_VIEW_KEY_CONTEXT, ContextView};
pub use context_logic::{
    ChunkSortOrder, ContextBreakpoint, ContextChunk, ContextChunkId, ContextSegment,
    ContextSegmentKind, ContextSnapshot, ContextViewEvent, PruneMark,
};
pub use context_math::{
    BreakpointMarker, GaugeGeometry, SegmentLayout, compute_breakpoint_markers,
    compute_gauge_geometry, compute_segment_layouts, effective_segments, effective_used_tokens,
    effective_window_tokens, format_tokens_short, pending_prune_chunk_ids, pending_prune_tokens,
    set_all_chunks_keep, set_chunk_keep, sort_chunks,
};
pub use empty_session::{
    ContextFileEntry, EmptySessionEvent, EmptySessionInput, EmptySessionShortcut, EmptySessionView,
    EmptyShortcutAction, RecentSessionItem,
};
pub use external_cli_auth::{
    ExternalCliRowPresentation, classify_external_cli_row, external_cli_via_label,
};
pub use first_run::{
    FIRST_RUN_KEY_CONTEXT, FirstRunEvent, FirstRunFolderOption, FirstRunImportSource,
    FirstRunInput, FirstRunProviderOption, FirstRunSelectedProvider, FirstRunView,
    compact_home_path, is_first_run_ready,
};
pub use provider_auth_logic::{
    ApiKeyFormState, AuthSaveOutcome, CustomProviderDraft, CustomProviderFormState,
    FREE_PROVIDER_ID, FREE_PROVIDER_NAME, ProviderAuthFormState, SecretKey, SignInMode,
    classify_sign_in_mode, count_first_run_chat_models, is_first_run_chat_model,
    pick_first_run_chat_model, validate_api_key_input, validate_custom_provider_form,
};
pub use settings::{SETTINGS_VIEW_KEY_CONTEXT, SettingsView};
pub use settings_logic::{
    DaemonSectionInfo, PermissionRuleItem, ProviderRowAction, RuleDecisionKind, RuleScope,
    SelectOptionItem, SettingControlKind, SettingsAction, SettingsEvent, SettingsInput,
    ThemeAction, classify_provider_row,
};
pub use settings_memory::*;
pub use settings_profiles::{
    ProfileSectionItem, ProfileSectionRow, profile_select_options, route_tier,
};
pub use settings_search::{
    DynamicRow, DynamicRowTarget, RankedSettingHit, RankedSettingsSearch, SearchableRow,
    SettingsFocusTarget, rank_settings_search, rank_settings_search_with_input,
};
pub use settings_sections::{RulesDraftOp, RulesDraftState, render_rules_section_interactive};
pub use usage::*;
