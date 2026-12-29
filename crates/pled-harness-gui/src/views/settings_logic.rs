//! Pure data models, control classification, locking, and validation helpers
//! for [`super::SettingsView`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use gpui::SharedString;
use pled_harness_config::registry::{self, Origin, SettingEntry, SettingKind, SettingsTab};
use pled_harness_config::toml;
use pled_harness_types::{
    AuthState, Config, McpServerInfo, NetworkStatus, PermissionRuleKindWire,
    PermissionRuleScopeWire, PermissionRuleWire, ProviderAuthInfo, RemotePairing, RemoteStatus,
    UpdateStatus,
};

use crate::overlays::models::ModelPickerView;
use crate::overlays::shortcuts::ShortcutEntry;
use crate::theme::ThemeMode;

use super::provider_auth_logic::{CustomProviderDraft, SecretKey};
use super::provider_overrides_logic::ProviderOverridesDraft;

/// Canonical dark built-in theme persisted to `gui.theme`.
pub const DARK_THEME_NAME: &str = crate::theme::DARK_THEME_ID;
/// Canonical light built-in theme persisted to `gui.theme`.
pub const LIGHT_THEME_NAME: &str = crate::theme::LIGHT_THEME_ID;

/// Maps a [`ThemeMode`] to the persisted `gui.theme` config value.
pub const fn theme_name_for_mode(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => DARK_THEME_NAME,
        ThemeMode::Light => LIGHT_THEME_NAME,
    }
}

/// Events emitted by [`super::SettingsView`].
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    Changed {
        key: &'static str,
        value: toml::Value,
    },
    Reset {
        key: &'static str,
    },
    Action(SettingsAction),
}

/// Non-key-value user actions triggered from [`super::SettingsView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    Close,
    SignInProvider(String),
    SaveApiKey {
        provider: String,
        key: SecretKey,
    },
    SaveCustomProvider {
        draft: CustomProviderDraft,
        is_new: bool,
    },
    SaveProviderOverrides(ProviderOverridesDraft),
    SignOutProvider(String),
    CheckProviderAuth,
    EditProvider(String),
    AddCustomProvider,
    EditMcpServer(String),
    AddMcpServer,
    ImportMcp,
    RestartDaemon,
    OpenDaemonLog,
    RemoveRule {
        kind: RuleDecisionKind,
        pattern: String,
        scope: RuleScope,
    },
    /// Add or remove a live permission rule (`Request::MutatePermissionRule`).
    MutatePermissionRule {
        scope: PermissionRuleScopeWire,
        kind: PermissionRuleKindWire,
        rule: String,
        remove: bool,
    },
    /// Clear all runtime `AllowSession` grants (`Request::ClearSessionPermissionGrants`).
    ClearSessionPermissionGrants,
    /// Start OAuth login for an HTTP MCP server (`Request::McpAuth`).
    McpAuth(String),
    /// Cancel an in-progress MCP OAuth login (`Request::CancelMcpAuth`).
    CancelMcpAuth(String),
    /// Clear stored OAuth tokens for an MCP server (`Request::McpLogout`).
    McpLogout(String),
    /// Ask the daemon for the network status (`Request::NetworkStatus`).
    NetworkRefresh,
    /// Measure the resolvers again (`Request::NetworkRetest`).
    NetworkRetest,
    /// Ask the daemon for the update status (`Request::UpdateStatus`).
    UpdateRefresh,
    /// Ask the release server now (`Request::UpdateCheck`).
    UpdateCheck,
    /// Install the newest release (`Request::UpdateInstall`).
    UpdateInstall,
    /// Measure the disk footprint again (`Request::DiskUsage`).
    DiskRefresh,
    /// Empty the cache folder (`Request::DiskClearCache`), after the page's confirm.
    DiskClearCache,
    /// Delete the rotated logs (`Request::DiskDeleteOldLogs`), after the page's confirm.
    DiskDeleteOldLogs,
    /// Ask the daemon for the telemetry status (`Request::TelemetryStatus`).
    TelemetryRefresh,
    /// Replace the telemetry id (`Request::TelemetryNewId`).
    TelemetryNewId,
    /// Delete everything the server holds under the id (`Request::TelemetryDeleteData`).
    TelemetryDeleteData,
    /// Ask the daemon for the remote-control status (`Request::RemoteStatus`).
    RemoteRefresh,
    /// Open a pairing offer (`Request::RemoteStartPairing`).
    RemoteStartPairing,
    /// Withdraw the open offer (`Request::RemoteCancelPairing`).
    RemoteCancelPairing,
    /// Rename a paired device (`Request::RemoteRenameDevice`).
    RemoteRename {
        device: String,
        name: String,
    },
    /// Forget a paired device (`Request::RemoteRevokeDevice`).
    RemoteRevoke {
        device: String,
    },
    /// Write `[providers.<provider>] proxy`; `None` = inherit (remove the key).
    SetProviderProxy {
        provider: String,
        value: Option<String>,
    },
    /// An action of the Appearance theme picker.
    Theme(ThemeAction),
    /// The model picker opens in this view from now on (`gui_prefs.json`).
    SetModelPickerView(ModelPickerView),
    /// Open a file picker to import and auto-apply a setup `.toml` file.
    ImportSetupFile,
}

/// What the theme picker asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeAction {
    /// Show theme `id` instead of the active one (hover preview); `None` ends the preview.
    Preview(Option<String>),
    /// Open the themes directory in the system file manager.
    OpenFolder,
    /// Write the active theme, fully resolved and commented, to the themes directory.
    Export,
    /// Pick a Zed theme JSON file and write Pled Harness themes from it.
    ImportZed,
    /// The Appearance tab opened or closed (the themes directory is watched while it is open).
    PageChanged,
}

/// Decision badge shown in the Permissions › Rules section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleDecisionKind {
    Allow,
    Ask,
    Deny,
}

impl RuleDecisionKind {
    /// Stable identifier (config vocabulary): used in keys, never translated.
    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }

    /// The badge text a person reads.
    pub fn display_label(self) -> String {
        match self {
            Self::Allow => pled_harness_i18n::t!("settings-rule-kind-allow"),
            Self::Ask => pled_harness_i18n::t!("settings-rule-kind-ask"),
            Self::Deny => pled_harness_i18n::t!("settings-rule-kind-deny"),
        }
    }
}

/// Scope of a remembered permission rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleScope {
    Everywhere,
    Project,
    Session,
}

impl RuleScope {
    pub fn label(self) -> String {
        match self {
            Self::Everywhere => pled_harness_i18n::t!("settings-rule-scope-everywhere"),
            Self::Project => pled_harness_i18n::t!("settings-rule-scope-project"),
            Self::Session => pled_harness_i18n::t!("settings-rule-scope-session"),
        }
    }
}

/// One remembered permission rule displayed in the Rules section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionRuleItem {
    pub kind: RuleDecisionKind,
    pub pattern: String,
    pub scope: RuleScope,
}

/// Live daemon status displayed in the `Shell` › Daemon section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonSectionInfo {
    pub version: SharedString,
    pub protocol_version: Option<u32>,
    pub socket_path: SharedString,
    pub memory_summary: SharedString,
    pub idle_shutdown: SharedString,
    pub log_path: SharedString,
    pub connected: bool,
}

/// Option pair rendered inside a `SegmentedControl` or `Popover` select list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOptionItem {
    pub value: SharedString,
    pub label: SharedString,
}

impl SelectOptionItem {
    pub fn from_raw(raw: &str) -> Self {
        let label = if raw.is_empty() {
            pled_harness_i18n::t!("common-default")
        } else {
            raw.to_owned()
        };
        Self {
            value: SharedString::from(raw.to_owned()),
            label: SharedString::from(label),
        }
    }
}

/// Complete caller-supplied snapshot for [`super::SettingsView`].
#[derive(Clone, Debug)]
pub struct SettingsInput {
    pub config: Config,
    pub config_path_display: SharedString,
    pub initial_tab: SettingsTab,
    pub initial_query: Option<String>,
    pub locked: BTreeMap<String, SharedString>,
    pub lock_env_overrides: bool,
    pub select_options: BTreeMap<String, Vec<SelectOptionItem>>,
    pub providers: Vec<ProviderAuthInfo>,
    pub models: Vec<pled_harness_types::ModelRoute>,
    pub mcp_servers: Vec<McpServerInfo>,
    pub shortcuts: Vec<ShortcutEntry>,
    pub daemon: Option<DaemonSectionInfo>,
    pub extra_rules: Vec<PermissionRuleItem>,
    /// Live permission rules from `Reply::PermissionRules`; `None` falls back to `config` + `extra_rules`.
    pub permission_rules: Option<Vec<PermissionRuleWire>>,
    /// MCP server names currently running an OAuth login flow (`mcp:<server>`).
    pub mcp_auth_in_progress: BTreeSet<String>,
    /// Where `auth.json` and `prefs.toml` live (Share setup reads them).
    pub paths: pled_harness_config::Paths,
    /// The daemon's network autotune (Settings › Network); `None` until it answers.
    pub network_status: Option<Box<NetworkStatus>>,
    /// The daemon's remote-control state (Settings › Remote); `None` until it answers.
    pub remote_status: Option<Box<RemoteStatus>>,
    /// The open pairing offer, shown as a QR code.
    pub remote_pairing: Option<Box<RemotePairing>>,
    /// The daemon's release status (Settings › Updates); `None` until it answers.
    pub update_status: Option<Box<UpdateStatus>>,
    /// Opt-in telemetry: the id and its page (Settings › Privacy); `None` until the daemon answers.
    pub telemetry_status: Option<Box<pled_harness_types::TelemetryStatus>>,
    /// What Pled Harness occupies on disk (Settings › Disk); `None` until the daemon answers.
    pub disk_usage: Option<Box<pled_harness_types::DiskUsage>>,
    /// The model picker's Simple / Advanced view (GUI-only, `gui_prefs.json`).
    pub model_picker_view: ModelPickerView,
    /// The remote host the window drives: only this computer's settings (and the host's disk
    /// usage, read-only) show. `None` for the local daemon.
    pub remote_host: Option<SharedString>,
}

impl Default for SettingsInput {
    fn default() -> Self {
        Self {
            config: Config::default(),
            config_path_display: "~/.config/pled/config.toml".into(),
            initial_tab: SettingsTab::Appearance,
            initial_query: None,
            locked: BTreeMap::new(),
            lock_env_overrides: true,
            select_options: BTreeMap::new(),
            providers: Vec::new(),
            models: Vec::new(),
            mcp_servers: Vec::new(),
            shortcuts: Vec::new(),
            daemon: None,
            extra_rules: Vec::new(),
            permission_rules: None,
            mcp_auth_in_progress: BTreeSet::new(),
            paths: pled_harness_config::Paths::discover(),
            network_status: None,
            remote_status: None,
            update_status: None,
            remote_pairing: None,
            telemetry_status: None,
            disk_usage: None,
            model_picker_view: ModelPickerView::default(),
            remote_host: None,
        }
    }
}

/// Concrete widget kind rendered for a setting row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingControlKind {
    Bool,
    Segmented {
        options: Vec<SelectOptionItem>,
    },
    Select {
        options: Vec<SelectOptionItem>,
    },
    /// Free-text input paired with a dropdown menu of suggested values (e.g. `voice.model`).
    SelectOrText {
        options: Vec<SelectOptionItem>,
    },
    Text,
    Locked {
        reason: SharedString,
    },
}

/// State of the "Reset" slot to the right of a setting's control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetSlot {
    /// No slot at all (switches: flipping the switch is its own reset).
    Absent,
    /// Slot keeps its width but paints nothing, so the control never shifts.
    Reserved,
    Shown,
}

/// Reset affordance for a row: value fields always reserve the slot, switches never get one.
pub fn reset_slot(control: &SettingControlKind, modified: bool) -> ResetSlot {
    match control {
        SettingControlKind::Bool | SettingControlKind::Locked { .. } => ResetSlot::Absent,
        SettingControlKind::Segmented { .. }
        | SettingControlKind::Select { .. }
        | SettingControlKind::SelectOrText { .. }
        | SettingControlKind::Text => {
            if modified {
                ResetSlot::Shown
            } else {
                ResetSlot::Reserved
            }
        }
    }
}

/// Maximum number of enum options shown inline as a `SegmentedControl` before
/// switching to a `Popover` dropdown list.
pub const MAX_SEGMENTED_OPTIONS: usize = 4;

/// Returns `true` when `options` fit cleanly inside an inline `SegmentedControl`.
pub fn should_use_segmented(options: &[&str]) -> bool {
    if !(2..=MAX_SEGMENTED_OPTIONS).contains(&options.len()) {
        return false;
    }
    let total_chars: usize = options
        .iter()
        .map(|o| if o.is_empty() { 7 } else { o.chars().count() })
        .sum();
    total_chars <= 38
}

/// Determines whether `entry` is locked (explicit lock or active env override).
pub fn resolve_setting_lock(
    entry: &SettingEntry,
    config: &Config,
    locked: &BTreeMap<String, SharedString>,
    lock_env_overrides: bool,
) -> Option<SharedString> {
    resolve_setting_lock_with(entry, locked, || {
        lock_env_overrides && registry::value_origin(config, entry) == Origin::Env
    })
}

pub(crate) fn resolve_setting_lock_with(
    entry: &SettingEntry,
    locked: &BTreeMap<String, SharedString>,
    is_env_overridden: impl FnOnce() -> bool,
) -> Option<SharedString> {
    if let Some(reason) = locked.get(entry.dotted_key) {
        return Some(reason.clone());
    }
    if is_env_overridden() {
        return Some(SharedString::from(env_override_reason(entry.dotted_key)));
    }
    None
}

fn env_override_reason(dotted_key: &str) -> String {
    match dotted_key {
        "provider.default" => pled_harness_i18n::t!("settings-lock-env-model"),
        "provider.effort" => pled_harness_i18n::t!("settings-lock-env-effort"),
        "permissions.default_mode" => pled_harness_i18n::t!("settings-lock-env-mode"),
        _ => pled_harness_i18n::t!("settings-lock-env-generic"),
    }
}

/// Chooses the UI control representation for `entry`.
pub fn classify_control(
    entry: &SettingEntry,
    lock_reason: Option<SharedString>,
    select_overrides: Option<&[SelectOptionItem]>,
) -> SettingControlKind {
    if let Some(reason) = lock_reason {
        return SettingControlKind::Locked { reason };
    }
    match entry.kind {
        SettingKind::Bool => SettingControlKind::Bool,
        SettingKind::Enum { options } => {
            // Labelled options (profile values) when the caller has them, else the raw ones.
            let items: Vec<SelectOptionItem> = match select_overrides.filter(|o| !o.is_empty()) {
                Some(labelled) => labelled.to_vec(),
                None => options
                    .iter()
                    .map(|o| SelectOptionItem::from_raw(o))
                    .collect(),
            };
            if should_use_segmented(options) {
                SettingControlKind::Segmented { options: items }
            } else {
                SettingControlKind::Select { options: items }
            }
        }
        SettingKind::String => {
            if let Some(options) = select_overrides.filter(|o| !o.is_empty()) {
                if entry.dotted_key == "voice.model" {
                    SettingControlKind::SelectOrText {
                        options: options.to_vec(),
                    }
                } else {
                    SettingControlKind::Select {
                        options: options.to_vec(),
                    }
                }
            } else {
                SettingControlKind::Text
            }
        }
        SettingKind::Integer { .. } | SettingKind::Float { .. } => SettingControlKind::Text,
    }
}

/// Returns whether a setting differs from its registry default and can be reset.
pub fn is_setting_modified(config: &Config, entry: &SettingEntry) -> bool {
    registry::is_modified(config, entry)
}

/// Result of validating and normalizing an edited setting text field.
#[derive(Clone, Debug, PartialEq)]
pub enum TextCommitResult {
    Value(toml::Value),
    Reset,
}

/// Validates a user-entered string for `entry`, treating an empty input on a setting
/// whose default is empty as a reset/unset request.
pub fn prepare_text_commit(
    entry: &'static SettingEntry,
    candidate: &str,
) -> Result<TextCommitResult, String> {
    if candidate.trim().is_empty() && entry.default_value.is_empty() {
        return Ok(TextCommitResult::Reset);
    }
    registry::validate_candidate(entry, candidate)
        .map(TextCommitResult::Value)
        .map_err(|err| err.to_string())
}

/// Formats a raw setting value for compact display.
pub fn format_display_value(entry: &SettingEntry, raw: &str) -> String {
    match entry.kind {
        SettingKind::Bool => {
            if raw == "true" {
                pled_harness_i18n::t!("common-on")
            } else {
                pled_harness_i18n::t!("common-off")
            }
        }
        SettingKind::Enum { .. }
        | SettingKind::Integer { .. }
        | SettingKind::Float { .. }
        | SettingKind::String => {
            if raw.is_empty() {
                pled_harness_i18n::t!("common-default")
            } else {
                raw.to_owned()
            }
        }
    }
}

/// Authentication control variant shown on a provider row in Settings › Providers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderRowAction {
    /// Local unauthenticated provider (e.g. Ollama, LM Studio): shows muted label, no sign-in/out.
    LocalNoSignIn,
    /// External CLI loop transport (`claude-sub`, `antigravity`): status + copyable hint + Check again.
    ExternalCli,
    /// Authenticated OAuth / API-key provider: shows Edit + Sign out.
    SignedIn,
    /// Unauthenticated or needs-attention OAuth / API-key provider: shows Sign in.
    SignedOut,
}

/// Classifies which authentication control a provider row should display.
pub fn classify_provider_row(info: &ProviderAuthInfo) -> ProviderRowAction {
    if info.auth_kind == "local" {
        return ProviderRowAction::LocalNoSignIn;
    }
    if info.auth_kind == "external_cli" {
        return ProviderRowAction::ExternalCli;
    }
    match info.state {
        AuthState::Configured => ProviderRowAction::SignedIn,
        AuthState::NeedsAttention { .. } | AuthState::NotConfigured => ProviderRowAction::SignedOut,
    }
}

/// Combines config `[permissions].allow`/`deny` with caller-supplied session/project rules.
pub fn collect_permission_rules(
    config: &Config,
    extra: &[PermissionRuleItem],
) -> Vec<PermissionRuleItem> {
    let mut out = Vec::with_capacity(
        extra.len() + config.permissions.allow.len() + config.permissions.deny.len(),
    );
    out.extend(extra.iter().cloned());
    for pat in &config.permissions.allow {
        out.push(PermissionRuleItem {
            kind: RuleDecisionKind::Allow,
            pattern: pat.clone(),
            scope: RuleScope::Everywhere,
        });
    }
    for pat in &config.permissions.deny {
        out.push(PermissionRuleItem {
            kind: RuleDecisionKind::Deny,
            pattern: pat.clone(),
            scope: RuleScope::Everywhere,
        });
    }
    out
}

/// OAuth status badge displayed on an MCP server row in Settings › Tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpAuthBadge {
    None,
    AuthRequired,
    Authorizing,
    SignedIn,
}

/// Classifies the OAuth badge and actions for an MCP server row.
pub fn classify_mcp_auth_state(
    info: Option<&McpServerInfo>,
    auth_in_progress: bool,
) -> McpAuthBadge {
    if auth_in_progress {
        McpAuthBadge::Authorizing
    } else if let Some(rt) = info {
        if rt.oauth_signed_in {
            McpAuthBadge::SignedIn
        } else if rt.auth_required {
            McpAuthBadge::AuthRequired
        } else {
            McpAuthBadge::None
        }
    } else {
        McpAuthBadge::None
    }
}

/// Maps UI [`RuleScope`] to the wire [`PermissionRuleScopeWire`].
pub const fn rule_scope_to_wire(scope: RuleScope) -> PermissionRuleScopeWire {
    match scope {
        RuleScope::Everywhere => PermissionRuleScopeWire::Global,
        RuleScope::Project => PermissionRuleScopeWire::Project,
        RuleScope::Session => PermissionRuleScopeWire::Session,
    }
}

/// Maps wire [`PermissionRuleScopeWire`] to UI [`RuleScope`].
pub const fn rule_scope_from_wire(scope: PermissionRuleScopeWire) -> RuleScope {
    match scope {
        PermissionRuleScopeWire::Global => RuleScope::Everywhere,
        PermissionRuleScopeWire::Project => RuleScope::Project,
        PermissionRuleScopeWire::Session => RuleScope::Session,
    }
}

/// Maps UI [`RuleDecisionKind`] to wire [`PermissionRuleKindWire`] (`Ask` has no wire counterpart).
pub const fn rule_kind_to_wire(kind: RuleDecisionKind) -> Option<PermissionRuleKindWire> {
    match kind {
        RuleDecisionKind::Allow => Some(PermissionRuleKindWire::Allow),
        RuleDecisionKind::Deny => Some(PermissionRuleKindWire::Deny),
        RuleDecisionKind::Ask => None,
    }
}

/// Maps wire [`PermissionRuleKindWire`] to UI [`RuleDecisionKind`].
pub const fn rule_kind_from_wire(kind: PermissionRuleKindWire) -> RuleDecisionKind {
    match kind {
        PermissionRuleKindWire::Allow => RuleDecisionKind::Allow,
        PermissionRuleKindWire::Deny => RuleDecisionKind::Deny,
    }
}

/// Builds the live permission rule list from `Reply::PermissionRules` when loaded, falling back
/// to config `[permissions].allow`/`deny` plus `extra` before the daemon answers.
pub fn collect_permission_rules_snapshot(
    config: &Config,
    live_rules: Option<&[PermissionRuleWire]>,
    extra: &[PermissionRuleItem],
) -> Vec<PermissionRuleItem> {
    if let Some(rules) = live_rules {
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(rules.len());
        for item in rules {
            let entry = PermissionRuleItem {
                kind: rule_kind_from_wire(item.kind),
                pattern: item.rule.clone(),
                scope: rule_scope_from_wire(item.scope),
            };
            let key = (item.scope, item.kind, item.rule.as_str());
            if seen.insert(key) {
                out.push(entry);
            }
        }
        return out;
    }
    collect_permission_rules(config, extra)
}

/// Counts active session-scoped permission grants in `rules`.
pub fn count_session_grants(rules: &[PermissionRuleItem]) -> usize {
    rules
        .iter()
        .filter(|r| r.scope == RuleScope::Session)
        .count()
}
