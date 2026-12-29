//! Guard for [`PROTOCOL_VERSION`]: the variant sets of `Request`, `Reply`,
//! `Event` and of every enum they carry on the wire are pinned in
//! [`PROTOCOL_SURFACE`], so adding, removing or renaming a variant fails here
//! until the version is bumped. Field-level changes are not seen; bump for those
//! by hand.

use super::*;
use crate::admin::{
    MemoryKindWire, MemoryScopeWire, PermissionRuleKindWire, PermissionRuleScopeWire,
};
use crate::config::{DnsMode, DnsProtocol};
use crate::context_breakdown::ContextKind;
use crate::economy::PromptVariant;
use crate::files::{FileAttachment, FileKind};
use crate::fusion::FusionRefusal;
use crate::mcp_cli::McpCliOp;
use crate::media::MediaKind;
use crate::message::{ContentBlock, ImageSource, MessageKind, Role};
use crate::model::{AutoEffortMode, Effort, ModelKind};
use crate::path_read::PathKind;
use crate::remote::RemoteLinkState;
use crate::reports::{BugCategory, FeedbackCategory, ReportSource};
use crate::schedule::{CronSchedule, MonitorCondition, MonitorStatus};
use crate::state::{
    AgentKind, AgentStatus, PermissionDecision, PlanStatus, ProgressSource, RiskLevel, TaskStatus,
    ToastLevel,
};
use crate::stream::{ProviderWait, StopReason};
use crate::transcript::{AgentMessageDirection, AgentReply, ToolStatus, TranscriptKind};
use crate::update::{UpdatePhase, UpdateSource};
use crate::usage_overview::UsagePeriod;

/// How an enum names its variant on the wire.
enum Tag {
    /// `"variant"` / `{"variant": …}`.
    External,
    /// `{"<field>": "variant", …}`.
    Internal(&'static str),
}

/// Every variant's wire name, read back from serde's own "unknown variant"
/// error (it lists the whole set), so the test cannot drift from the derive.
fn variant_names<T: serde::de::DeserializeOwned + std::fmt::Debug>(tag: Tag) -> Vec<String> {
    const BOGUS: &str = r"\u0000no such variant";
    let json = match tag {
        Tag::External => format!("\"{BOGUS}\""),
        Tag::Internal(field) => format!("{{\"{field}\":\"{BOGUS}\"}}"),
    };
    let message = serde_json::from_str::<T>(&json)
        .expect_err("a variant named NUL cannot exist")
        .to_string();
    // "expected one of `a`, `b`", "expected `a` or `b`", "expected `a`".
    let (_, list) = message
        .split_once("expected ")
        .unwrap_or_else(|| panic!("serde error without a variant list: {message}"));
    let mut names: Vec<String> = list
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    assert!(!names.is_empty(), "no variants parsed from: {message}");
    names.sort();
    names
}

macro_rules! surface_of {
    ($($ty:ty => $tag:expr),* $(,)?) => {
        vec![$((stringify!($ty), variant_names::<$ty>($tag))),*]
    };
}

fn surface() -> String {
    use Tag::{External, Internal};
    let enums = surface_of![
        Request => Internal("type"),
        Reply => Internal("type"),
        FusionRefusal => Internal("kind"),
        Event => Internal("type"),
        Attach => Internal("kind"),
        AuthState => Internal("type"),
        LoginStage => Internal("type"),
        PluginCommandOutcome => Internal("kind"),
        ExplainLevel => External,
        TurnStop => Internal("kind"),
        SessionStatusKind => External,
        TranscriptKind => Internal("kind"),
        ToolStatus => External,
        AgentMessageDirection => External,
        AgentReply => Internal("outcome"),
        AgentKind => External,
        AgentStatus => External,
        PlanStatus => External,
        TaskStatus => External,
        ProgressSource => External,
        RiskLevel => External,
        PermissionDecision => External,
        ToastLevel => External,
        Mode => External,
        Effort => External,
        AutoEffortMode => External,
        ModelKind => External,
        CronSchedule => Internal("kind"),
        MonitorCondition => Internal("kind"),
        MonitorStatus => External,
        ContentBlock => Internal("type"),
        ImageSource => External,
        Role => External,
        MessageKind => External,
        StopReason => External,
        ProviderWait => Internal("kind"),
        DnsMode => External,
        DnsProtocol => External,
        ContextKind => External,
        BulkSessionOp => External,
        RemoteLinkState => External,
        UpdatePhase => Internal("kind"),
        PathKind => External,
        McpCliOp => Internal("op"),
        ClientFrontend => External,
        UpdateSource => External,
        FileKind => External,
        FileAttachment => Internal("kind"),
        VoiceStreamMode => External,
        BugCategory => External,
        FeedbackCategory => External,
        ReportSource => External,
        PromptVariant => External,
        UsagePeriod => External,
        MediaKind => External,
        MemoryScopeWire => External,
        MemoryKindWire => External,
        PermissionRuleScopeWire => External,
        PermissionRuleKindWire => External,
    ];
    let mut out = String::new();
    for (kind, names) in enums {
        for name in names {
            out.push_str(&format!("{kind}:{name}\n"));
        }
    }
    out
}

/// FNV-1a: stable across Rust releases, unlike `DefaultHasher`.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn wire_variant_set_changes_bump_the_protocol_version() {
    let surface = surface();
    let hash = fnv1a(&surface);
    let (pinned_version, pinned_hash) = PROTOCOL_SURFACE;
    // Not bumped yet → the next version; already bumped → the current one.
    let target = if pinned_version == PROTOCOL_VERSION {
        PROTOCOL_VERSION + 1
    } else {
        PROTOCOL_VERSION
    };
    assert!(
        pinned_version == PROTOCOL_VERSION && pinned_hash == hash,
        "the wire enum variant set changed (or PROTOCOL_VERSION moved alone).\n\
         Set PROTOCOL_VERSION to {target} in pled-harness-types/src/protocol.rs and\n\
         PROTOCOL_SURFACE = ({target}, {hash:#018x});\n\
         a client of this build would otherwise talk to an older daemon that cannot parse it.\n\
         current surface:\n{surface}"
    );
}

#[test]
fn hello_accepts_older_clients_but_not_free_form_frontend_names() {
    let mut hello = serde_json::json!({"client_id":"cli_1", "app_version":"1.0", "protocol":27});
    let old: ClientHello = serde_json::from_value(hello.clone()).unwrap();
    assert_eq!(old.frontend, None);
    hello["frontend"] = "run".into();
    let run: ClientHello = serde_json::from_value(hello.clone()).unwrap();
    assert_eq!(run.frontend, Some(ClientFrontend::Run));
    hello["frontend"] = "private-workstation".into();
    assert!(serde_json::from_value::<ClientHello>(hello).is_err());
}

#[test]
fn protocol_mismatch_message_round_trips_the_daemon_protocol() {
    let message = protocol_mismatch_message(99);
    assert_eq!(parse_protocol_mismatch(&message), Some(PROTOCOL_VERSION));
    // The exact text daemons of protocol 13 and older send.
    assert_eq!(
        parse_protocol_mismatch(
            "protocol version mismatch: client protocol is 14, daemon requires 13"
        ),
        Some(13)
    );
    assert_eq!(parse_protocol_mismatch("daemon error: other"), None);
}

#[test]
fn running_work_names_what_runs() {
    let work = RunningWork {
        sessions: 2,
        turns: 2,
        tasks: 0,
        monitors: 1,
    };
    assert_eq!(work.to_string(), "2 turns, 1 monitor running");
    assert!(!work.is_none());
    assert_eq!(RunningWork::default().to_string(), "nothing running");
}
