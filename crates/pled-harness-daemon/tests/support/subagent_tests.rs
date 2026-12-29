//! What the orchestrator and its children actually receive from the turn loop.

use super::*;
use pled_harness_provider::CompletionRequest;
use pled_harness_types::{ClientFrontend, ContentBlock, ModelInfo, PermissionDecision};
use serde_json::{Value, json};

async fn setup(mode: Mode) -> (tempfile::TempDir, Arc<Core>, Arc<MockProvider>, SessionId) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let mock = Arc::new(MockProvider::new("mock"));
    mock.set_models(
        ["gpt-6.2-sol", "gpt-5.5", "claude-sonnet-5-5", "gpt-6-astra"]
            .into_iter()
            .map(|model| ModelInfo {
                route: ModelRoute::new("mock", model),
                display_name: model.into(),
                ..Default::default()
            })
            .collect(),
    );
    let marketplace = Arc::new(Marketplace::new(
        Arc::new(HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        paths.cache_dir.join("plugins"),
        pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
    ));
    let core = build_test_core_with_marketplace_and_mock(
        &tmp,
        test_config(3600),
        marketplace,
        mock.clone(),
    )
    .await;
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().into(),
            model: Some(ModelRoute::new("mock", "gpt-6.2-sol")),
            effort: None,
            mode: Some(mode),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    session.meta.write().unwrap().name = Some("test".into());
    (tmp, core, mock, id)
}

fn agent(input: Value) -> MockResponse {
    MockResponse::ToolCalls {
        text: None,
        calls: vec![("agent".into(), input)],
    }
}

fn results(request: &CompletionRequest) -> impl Iterator<Item = (&str, bool)> {
    request
        .messages
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|block| {
            if let ContentBlock::ToolResult {
                content, is_error, ..
            } = block
            {
                Some((content.as_str(), *is_error))
            } else {
                None
            }
        })
}

#[tokio::test]
async fn headless_or_bypass_lists_only_usable_routes_and_denies_once() {
    for (mode, frontend) in [
        (Mode::Build, ClientFrontend::Run),
        (Mode::Bypass, ClientFrontend::Run),
        (Mode::Bypass, ClientFrontend::Gui),
    ] {
        let (tmp, core, mock, id) = setup(mode).await;
        let session = core.session(&id).unwrap();
        let headless = frontend == ClientFrontend::Run;
        // Exercise the Run hello independently of bypass. A bypass UI can still
        // answer an explicit cross-family request, never silently authorize it.
        let paths = pled_harness_config::Paths::under(tmp.path());
        let (mut writer, mut lines, connection) = serve_pair(core.clone(), paths).await;
        let hello = Request::Hello(ClientHello {
            client_id: ClientId::generate(),
            app_version: "0.1.0".into(),
            protocol: PROTOCOL_VERSION,
            frontend: Some(frontend),
        });
        send_env(&mut writer, &Envelope { id: 1, req: hello }).await;
        assert!(matches!(
            read_reply(&mut lines, 1).await,
            Reply::Hello { .. }
        ));
        let attach = Request::Attach(Attach::Resume {
            session: id.clone(),
        });
        send_env(&mut writer, &Envelope { id: 2, req: attach }).await;
        assert!(matches!(
            read_reply(&mut lines, 2).await,
            Reply::Attached(_)
        ));
        mock.push(agent(json!({"action":"models"})));
        mock.push(agent(json!({
            "action":"spawn", "prompt":"inspect", "model":"mock/claude-sonnet-5-5"
        })));
        mock.push(MockResponse::Text("done".into()));
        let mut events = core.subscribe(&id).unwrap();
        session.submit_user_message("go".into()).await.unwrap();
        let mut prompts = 0;
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match events.recv().await.unwrap().1 {
                    Event::PermissionRequested(req) => {
                        assert_eq!(req.tool, "agent.route");
                        prompts += 1;
                        assert!(session.resolve_permission(
                            &req.id,
                            PermissionDecision::Deny,
                            Some("not allowed".into())
                        ));
                    }
                    Event::TurnEnded { agent, .. } if agent.is_main() => break,
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(prompts, usize::from(!headless));
        assert_eq!(session.agent_infos().len(), 1);
        let requests = mock.requests();
        assert_eq!(requests.len(), 3);
        let (listing, failed) = results(&requests[1]).next().unwrap();
        assert!(!failed && listing.contains("mock/gpt-5.5"), "{listing}");
        assert!(
            !listing.contains("claude") && !listing.contains("astra"),
            "{listing}"
        );
        let (error, failed) = results(&requests[2]).last().unwrap();
        assert!(
            failed
                && error.contains("agent.route")
                && error.contains("mock/gpt-6.2-sol")
                && error.contains("mock/gpt-5.5"),
            "{error}"
        );
        assert!(!error.contains("astra"), "{error}");
        if !headless {
            assert!(error.contains("not allowed"), "{error}");
        }
        send_detach(&mut writer, &mut lines, 3).await;
        drop(writer);
        drop(lines);
        connection.await.unwrap();
        core.shutdown().await;
    }
}

#[tokio::test]
async fn agent_spawn_defaults_and_restrictions_reach_the_child_request() {
    for (mut input, read, write, bash) in [
        (json!({}), true, true, true),
        (json!({"tools":[], "exclude_tools":[]}), true, true, true),
        (json!({"tools":[], "kind":"explore"}), true, false, false),
        (json!({"tools":["bash"]}), false, false, true),
        (json!({"tools":["report_status"]}), false, false, false),
        (
            json!({"tools":["read"], "exclude_tools":["read"]}),
            false,
            false,
            false,
        ),
    ] {
        let (_tmp, core, mock, id) = setup(Mode::Bypass).await;
        input["action"] = json!("spawn");
        input["prompt"] = json!("child task");
        mock.push(agent(input.clone()));
        // The parent and child can make their next requests in either order.
        for _ in 0..3 {
            mock.push(MockResponse::Text("done".into()));
        }
        let mut events = core.subscribe(&id).unwrap();
        let session = core.session(&id).unwrap();
        session.submit_user_message("go".into()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut parent, mut child) = (false, false);
            while !parent || !child {
                if let Event::TurnEnded { agent, .. } = events.recv().await.unwrap().1 {
                    parent |= agent.is_main();
                    child |= !agent.is_main();
                }
            }
        })
        .await
        .unwrap();
        let requests = mock.requests();
        let child = requests
            .iter()
            .find(|r| r.messages.iter().any(|m| m.text().contains("child task")))
            .unwrap();
        let has = |name: &str| child.tools.iter().any(|tool| tool.name == name);
        assert_eq!(
            (has("read"), has("write"), has("bash")),
            (read, write, bash),
            "{input}"
        );
        assert!(!has("agent"));
        let (spawn, error) = requests.iter().flat_map(results).next().unwrap();
        assert!(!error, "{spawn}");
        assert_eq!(
            spawn.contains("no work tools"),
            !read && !write && !bash,
            "{spawn}"
        );
        core.shutdown().await;
    }
}
