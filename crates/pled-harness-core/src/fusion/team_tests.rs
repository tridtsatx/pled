//! Devin Fusion end to end on mock providers: choosing the pair, delegating,
//! the sidekick's questions and failures, and what the lead reads back.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pled_harness_provider::{CompletionRequest, EventStream, Provider, ProviderError};
use pled_harness_tools::builtin;
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, CallId, Config, Event, FusionChoice, FusionPick,
    Message, ModelInfo, ModelRoute, RoleTier, SessionId, SessionMeta, StopReason, StreamEvent,
    TurnStop, Usage,
};

use super::rules::{Outcome, SIDEKICK_MAX_FAILURES, Signal};
use crate::agent::{Agent, History};
use crate::session::Session;
use crate::turn;

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

type Step = Vec<StreamEvent>;

fn text_step(text: &str) -> Step {
    vec![
        StreamEvent::TextDelta { text: text.into() },
        StreamEvent::Usage(Usage {
            input_tokens: 7,
            output_tokens: 3,
            ..Usage::default()
        }),
        StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        },
    ]
}

fn call_step(call_id: &str, name: &str, input: serde_json::Value) -> Step {
    vec![
        StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new(call_id.to_string()),
            name: name.to_string(),
        },
        StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: input.to_string(),
        },
        StreamEvent::MessageEnd {
            stop: StopReason::ToolUse,
        },
    ]
}

/// What one model of the mock Devin answers, and what it was asked.
#[derive(Default)]
struct Script {
    steps: Mutex<Vec<Step>>,
    seen: Mutex<Vec<CompletionRequest>>,
}

impl Script {
    fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps),
            seen: Mutex::default(),
        })
    }

    fn requests(&self) -> Vec<CompletionRequest> {
        self.seen.lock().unwrap().clone()
    }
}

/// A Devin look-alike with a model in every tier; opus and swe have scripts.
/// `fails` names models whose calls error.
struct MockDevin {
    scripts: HashMap<String, Arc<Script>>,
    fails: HashSet<String>,
}

#[async_trait]
impl Provider for MockDevin {
    fn id(&self) -> &str {
        "devin"
    }

    fn supports_fusion(&self) -> bool {
        true
    }

    async fn complete(&self, request: CompletionRequest) -> Result<EventStream, ProviderError> {
        let model = request.model.clone();
        let script = self.scripts.get(&model).cloned().unwrap_or_default();
        let index = {
            let mut seen = script.seen.lock().unwrap();
            seen.push(request);
            seen.len() - 1
        };
        if self.fails.contains(&model) {
            return Err(ProviderError::Config(format!(
                "{model} is scripted to fail"
            )));
        }
        let step = script
            .steps
            .lock()
            .unwrap()
            .get(index)
            .cloned()
            .unwrap_or_default();
        Ok(Box::pin(futures::stream::iter(step.into_iter().map(Ok))))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self.fallback_models())
    }

    fn fallback_models(&self) -> Vec<ModelInfo> {
        [
            ("opus", 60.0),
            ("swe", 35.0),
            ("flash", 20.0),
            ("nano", 5.0),
            ("fusion", 0.0),
        ]
        .into_iter()
        .map(|(id, intelligence)| {
            let mut info = self.model_info(id);
            info.intelligence = (intelligence > 0.0).then_some(intelligence);
            info
        })
        .collect()
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("devin", model),
            display_name: model.into(),
            context_window: Some(200_000),
            supports_reasoning: false,
            ..ModelInfo::default()
        }
    }
}

/// An ordinary provider: Fusion refuses it.
struct Plain;

#[async_trait]
impl Provider for Plain {
    fn id(&self) -> &str {
        "plain"
    }

    async fn complete(&self, _request: CompletionRequest) -> Result<EventStream, ProviderError> {
        Ok(Box::pin(futures::stream::iter(
            text_step("ok").into_iter().map(Ok),
        )))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("m")])
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("plain", model),
            display_name: model.into(),
            ..ModelInfo::default()
        }
    }
}

#[derive(Default)]
struct Cast {
    opus: Vec<Step>,
    swe: Vec<Step>,
    swe_fails: bool,
    sidekick_role: Option<RoleTier>,
    /// The legacy per-turn `ui.fusion` pair is configured too.
    legacy_pair: bool,
}

struct Fx {
    _temp: tempfile::TempDir,
    session: Arc<Session>,
    lead: Arc<Agent>,
    opus: Arc<Script>,
    swe: Arc<Script>,
}

fn lead_route() -> ModelRoute {
    ModelRoute::new("devin", "opus")
}

fn sidekick_route() -> ModelRoute {
    ModelRoute::new("devin", "swe")
}

fn choice() -> FusionChoice {
    FusionChoice {
        provider: Some("devin".into()),
        lead: Some(lead_route()),
        sidekick: Some(sidekick_route()),
    }
}

async fn fx(cast: Cast) -> Fx {
    let temp = tempfile::tempdir().unwrap();
    let id = SessionId::new(format!(
        "fusion-team-{}",
        SEQUENCE.fetch_add(1, Ordering::SeqCst)
    ));
    let now = pled_harness_types::now_ms();
    let start = ModelRoute::new("plain", "m");
    let meta = SessionMeta {
        created_at_ms: now,
        updated_at_ms: now,
        effort: pled_harness_types::Effort::High,
        mode: pled_harness_types::Mode::Auto,
        ..SessionMeta::new(id.clone(), temp.path().to_path_buf(), start.clone())
    };
    let info = AgentInfo {
        id: AgentId::main(),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Idle,
        activity: None,
        started_at_ms: now,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: start.clone(),
        effort: pled_harness_types::Effort::High,
        parent: None,
        summary: None,
        error: None,
    };
    let all = builtin::builtin_tools(&Default::default());
    let lead = Arc::new(Agent::new(
        AgentId::main(),
        info,
        History::default(),
        pled_harness_tools::orchestrator_tools(&all, false),
        200,
        None,
    ));
    let mut agents = BTreeMap::new();
    agents.insert(AgentId::main(), lead.clone());

    let opus = Script::new(cast.opus);
    let swe = Script::new(cast.swe);
    let mut providers = pled_harness_provider::ProviderRegistry::empty();
    providers.insert(Arc::new(MockDevin {
        scripts: HashMap::from([
            ("opus".to_string(), opus.clone()),
            ("swe".to_string(), swe.clone()),
        ]),
        fails: cast
            .swe_fails
            .then(|| "swe".to_string())
            .into_iter()
            .collect(),
    }));
    providers.insert(Arc::new(Plain));
    providers.set_default_route(Some(start));

    let mut config = Config::default();
    if let Some(role) = cast.sidekick_role {
        config.roles.sidekick = role;
    }
    if cast.legacy_pair {
        config.ui.fusion = Some(pled_harness_types::config::FusionConfig {
            planner: "devin/opus".into(),
            implementer: "devin/swe".into(),
        });
    }
    let store = pled_harness_store::Store::open_in_memory().unwrap();
    store.upsert_session(&meta).await.unwrap();
    let session = Arc::new(Session {
        id,
        meta: std::sync::RwLock::new(meta),
        agents: std::sync::RwLock::new(agents),
        agent_aliases: Mutex::new(HashMap::new()),
        plan: std::sync::RwLock::new(Default::default()),
        usage: std::sync::RwLock::new(Default::default()),
        permissions: crate::permissions::PermissionState::default(),
        questions: crate::questions::QuestionState::default(),
        events: crate::transcript::EventSink::new(),
        tasks: pled_harness_exec::TaskManager::new(
            temp.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        ),
        git_mark: Default::default(),
        fusion_team: Default::default(),
        plan_write: Default::default(),
        meta_write: Default::default(),
        uploads_root: None,
        store,
        submit_lock: tokio::sync::Mutex::new(()),
        closed: std::sync::atomic::AtomicBool::new(false),
        beginner_mode: std::sync::atomic::AtomicBool::new(false),
        recovery_admissions: Mutex::new(VecDeque::new()),
        config: Arc::new(config),
        providers: Arc::new(providers),
        tools: std::sync::RwLock::new(all),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        app_version: "test".into(),
        skills: pled_harness_skills::SkillOverlay::default(),
        scheduler: crate::schedule::Scheduler::new(),
        model_flags: std::sync::RwLock::new(HashMap::new()),
        global_events: crate::transcript::EventSink::new(),
        idle_watch: crate::core::IdleWatch::default(),
        ledger: crate::ledger::FileLedger::new(),
        settings_lock: tokio::sync::Mutex::new(()),
        efforts_cache: Default::default(),
    });
    Fx {
        _temp: temp,
        session,
        lead,
        opus,
        swe,
    }
}

fn lead_tools(fx: &Fx) -> Vec<String> {
    fx.lead
        .tools
        .read()
        .unwrap()
        .names()
        .map(str::to_string)
        .collect()
}

fn has_delegate(fx: &Fx) -> bool {
    lead_tools(fx).iter().any(|name| name == "delegate")
}

fn sidekicks(fx: &Fx) -> Vec<AgentInfo> {
    fx.session
        .agents
        .read()
        .unwrap()
        .values()
        .map(|agent| agent.info())
        .filter(super::is_sidekick)
        .collect()
}

/// Wait until the sidekick's newest card is `status`.
async fn sidekick_reaches(fx: &Fx, status: AgentStatus) {
    let mut events = fx.session.events.subscribe();
    let reached = |fx: &Fx| {
        sidekicks(fx)
            .last()
            .is_some_and(|info| info.status == status)
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !reached(fx) {
            match events.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("event stream closed: {error}"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the sidekick never reached {status:?}: {:?}", sidekicks(fx)));
}

/// Everything the lead has been shown so far: what is folded into its history
/// and what still waits in its queue. A report or a notice wakes the lead, so
/// whether it is read yet is a race the tests must not depend on.
fn lead_has_seen(agent: &Agent) -> String {
    let history: Vec<String> = agent
        .history
        .lock()
        .unwrap()
        .messages
        .iter()
        .map(|message| message.text())
        .collect();
    let queued = crate::inject::render_injections(&agent.injections.peek_all(), 100_000).text();
    format!("{}\n{queued}", history.join("\n"))
}

/// Wait until the lead has been shown `needle`; the text it was shown by then.
async fn lead_sees(fx: &Fx, needle: &str) -> String {
    let mut events = fx.session.events.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let seen = lead_has_seen(&fx.lead);
            if seen.contains(needle) {
                return seen;
            }
            match events.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("event stream closed: {error}"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "the lead was never shown {needle:?}: {}",
            lead_has_seen(&fx.lead)
        )
    })
}

/// Tool-result texts of a request, in order.
fn tool_results(request: &CompletionRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .flat_map(|message| message.content.iter())
        .filter_map(|block| match block {
            pled_harness_types::ContentBlock::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- choosing the pair

#[tokio::test]
async fn fusion_runs_the_session_on_the_lead_and_persists_the_pair() {
    let fx = fx(Cast::default()).await;
    let mut events = fx.session.events.subscribe();
    assert!(!has_delegate(&fx), "no delegate tool outside Fusion");

    fx.session.set_fusion(Some(choice())).await.unwrap();

    let meta = fx.session.meta();
    assert_eq!(meta.model, lead_route(), "the session model is the lead's");
    assert_eq!(
        meta.fusion,
        Some(FusionPick {
            lead: lead_route(),
            sidekick: sidekick_route()
        })
    );
    assert!(has_delegate(&fx), "the lead gets the delegate tool");
    // The update every client renders its chip from carries the pair.
    let mut announced = None;
    while let Ok((_, event)) = events.try_recv() {
        if let Event::SessionUpdated(meta) = event {
            announced = meta.fusion;
        }
    }
    assert_eq!(announced.map(|pick| pick.sidekick), Some(sidekick_route()));
    // And the store keeps it for the next open.
    fx.session
        .store
        .upsert_session(&fx.session.meta())
        .await
        .unwrap();
    let stored = fx
        .session
        .store
        .get_session(&fx.session.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.fusion, fx.session.fusion_pick());
}

#[tokio::test]
async fn unset_halves_default_by_tier() {
    let fx = fx(Cast::default()).await;
    fx.session
        .set_fusion(Some(FusionChoice {
            provider: Some("devin".into()),
            ..Default::default()
        }))
        .await
        .unwrap();
    let pick = fx.session.fusion_pick().unwrap();
    assert_eq!(pick.lead, lead_route(), "the frontier model leads");
    assert_eq!(
        pick.sidekick,
        sidekick_route(),
        "the standard model assists"
    );
}

#[tokio::test]
async fn automatic_sidekick_uses_the_configured_role_instead_of_standard() {
    for (role, expected) in [
        (RoleTier::Session, "opus"),
        (RoleTier::Frontier, "opus"),
        (RoleTier::Standard, "swe"),
        (RoleTier::Flash, "flash"),
        (RoleTier::Nano, "nano"),
    ] {
        let fx = fx(Cast {
            sidekick_role: Some(role),
            ..Default::default()
        })
        .await;
        fx.session
            .set_fusion(Some(FusionChoice {
                provider: Some("devin".into()),
                lead: Some(lead_route()),
                sidekick: None,
            }))
            .await
            .unwrap();
        let pick = fx.session.fusion_pick().unwrap();
        assert_eq!(pick.lead, lead_route());
        assert_eq!(
            pick.sidekick,
            ModelRoute::new("devin", expected),
            "{role:?}"
        );
    }
}

#[tokio::test]
async fn a_manual_pair_survives_off_and_restoration_despite_a_different_sidekick_role() {
    let fx = fx(Cast {
        sidekick_role: Some(RoleTier::Flash),
        ..Default::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    let expected = FusionPick {
        lead: lead_route(),
        sidekick: sidekick_route(),
    };
    assert_eq!(fx.session.fusion_pick(), Some(expected.clone()));
    fx.session
        .store
        .upsert_session(&fx.session.meta())
        .await
        .unwrap();
    let saved = fx
        .session
        .store
        .get_session(&fx.session.id)
        .await
        .unwrap()
        .unwrap()
        .fusion
        .unwrap();

    fx.session.set_fusion(None).await.unwrap();
    assert_eq!(fx.session.meta().model, lead_route());
    assert!(!fx.session.fusion_active());
    fx.session
        .set_fusion(Some(FusionChoice {
            provider: Some("devin".into()),
            lead: Some(saved.lead),
            sidekick: Some(saved.sidekick),
        }))
        .await
        .unwrap();
    assert_eq!(fx.session.fusion_pick(), Some(expected));
}

#[tokio::test]
async fn the_virtual_fusion_model_selects_the_default_pair() {
    let fx = fx(Cast::default()).await;
    fx.session
        .set_model(ModelRoute::new(
            "devin",
            pled_harness_types::FUSION_MODEL_ID,
        ))
        .await
        .unwrap();
    assert_eq!(fx.session.meta().model, lead_route());
    assert!(fx.session.fusion_active());
}

#[tokio::test]
async fn only_devin_zdr_off_and_real_models_are_accepted() {
    let fx = fx(Cast::default()).await;
    let plain = fx
        .session
        .set_fusion(Some(FusionChoice {
            provider: Some("plain".into()),
            ..Default::default()
        }))
        .await
        .unwrap_err();
    assert!(matches!(plain, crate::CoreError::Fusion(
        pled_harness_types::FusionRefusal::UnsupportedProvider { provider }
    ) if provider == "plain"));

    let itself = fx
        .session
        .set_fusion(Some(FusionChoice {
            lead: Some(ModelRoute::new("devin", "fusion")),
            ..choice()
        }))
        .await
        .unwrap_err();
    assert!(matches!(
        itself,
        crate::CoreError::Fusion(pled_harness_types::FusionRefusal::Recursive)
    ));

    fx.session.meta.write().unwrap().zdr = true;
    let zdr = fx.session.set_fusion(Some(choice())).await.unwrap_err();
    assert!(matches!(
        zdr,
        crate::CoreError::Fusion(pled_harness_types::FusionRefusal::Zdr)
    ));
    assert!(!fx.session.fusion_active(), "a refusal changes nothing");
    assert!(!has_delegate(&fx));
}

#[tokio::test]
async fn choosing_another_model_leaves_fusion_but_the_lead_does_not() {
    let fx = fx(Cast::default()).await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    // Re-selecting the lead is not leaving.
    fx.session.set_model(lead_route()).await.unwrap();
    assert!(fx.session.fusion_active());

    fx.session
        .set_model(ModelRoute::new("plain", "m"))
        .await
        .unwrap();
    assert!(!fx.session.fusion_active());
    assert!(!has_delegate(&fx), "delegate goes with the mode");
    assert_eq!(fx.session.meta().model, ModelRoute::new("plain", "m"));
}

#[tokio::test]
async fn turning_fusion_off_keeps_the_lead_as_the_model() {
    let fx = fx(Cast::default()).await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    fx.session.set_fusion(None).await.unwrap();
    assert!(!fx.session.fusion_active());
    assert_eq!(fx.session.meta().model, lead_route());
    assert!(!has_delegate(&fx));
}

#[tokio::test]
async fn the_per_turn_plan_pipeline_stands_down_in_fusion() {
    let fx = fx(Cast {
        legacy_pair: true,
        ..Cast::default()
    })
    .await;
    assert!(super::routes_for(&fx.session, &fx.lead).is_some());
    fx.session.set_fusion(Some(choice())).await.unwrap();
    assert!(
        super::routes_for(&fx.session, &fx.lead).is_none(),
        "a third model per turn on top of the sidekick would double-bill"
    );
}

// ---------------------------------------------------------------- delegation

async fn persist_user(fx: &Fx, text: &str) {
    turn::persist_history_message(&fx.session, &fx.lead, Message::user(text))
        .await
        .unwrap();
}

/// Wait for `count` main-agent turns to end (a delegation re-drives the lead).
async fn wait_main_turns(
    events: &mut tokio::sync::broadcast::Receiver<(u64, Event)>,
    count: usize,
) {
    let mut ended = 0;
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while ended < count {
            if let Ok((_, Event::TurnEnded { agent, stop, .. })) = events.recv().await
                && agent.is_main()
            {
                assert!(matches!(stop, TurnStop::Completed), "{stop:?}");
                ended += 1;
            }
        }
    })
    .await
    .expect("the lead's turns did not end");
}

async fn wait_for_requests(script: &Script, count: usize) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while script.requests().len() < count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the model was not called");
}

/// Wait until `runs` sidekick runs have failed (one failed card each).
async fn sidekick_failed_runs(fx: &Fx, runs: usize) {
    let mut events = fx.session.events.subscribe();
    let failed = |fx: &Fx| {
        sidekicks(fx)
            .iter()
            .filter(|info| info.status == AgentStatus::Failed)
            .count()
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while failed(fx) < runs {
            match events.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("event stream closed: {error}"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("failed runs never reached {runs}: {:?}", sidekicks(fx)));
    // The report injection and the verdict are queued right after the status.
    wait_standing_failures(fx, runs as u32).await;
}

async fn wait_standing_failures(fx: &Fx, failures: u32) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while fx.session.fusion_team.standing().failures < failures {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the rules never saw the failure");
}

// Delegation, questions, failures and the report cap.
#[path = "team_flow_tests.rs"]
mod flow;
