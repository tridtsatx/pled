use std::sync::Mutex;

use pled_harness_types::{Config, McpServerInfo, PluginInfo, Request};

use crate::commands;
use crate::keys::Action;
use crate::state::AppState;
use crate::ui::input::command_inline_hint;

static TEST_MUTEX: Mutex<()> = Mutex::new(());

fn make_test_state() -> AppState {
    let config = Config::default();
    AppState::new(config, "0.1.0".into(), 120, 34)
}

#[test]
fn test_mcp_prompt_registration_and_execution() {
    let _guard = TEST_MUTEX.lock().unwrap();
    commands::clear_dynamic_commands();
    let mut state = make_test_state();

    let server = McpServerInfo {
        name: "my_server".into(),
        status: "ready".into(),
        error: None,
        tools: 1,
        resources: 0,
        prompts: 2,
        prompt_names: vec!["review".into(), "summarize".into()],
    };
    commands::register_mcp_servers(&[server]);

    // 1. Registered in commands
    let all = commands::all_commands();
    assert!(all.iter().any(|c| c.name == "mcp:my_server:review"));
    assert!(all.iter().any(|c| c.name == "mcp:my_server:summarize"));

    // 2. Matching prefix
    let matches = commands::matching("mcp:my_server");
    assert_eq!(matches.len(), 2);

    // 3. Inline hint
    let hint = command_inline_hint("/mcp:my_server:review");
    assert_eq!(hint, Some(" [key=value ...]".into()));

    // 4. Execution with key=value pairs and ignored tokens
    let actions = commands::execute(
        &mut state,
        "/mcp:my_server:review pr=100 branch=main positional_token verbose=true",
    );
    assert_eq!(actions.len(), 1);
    match &actions[0] {
        crate::keys::Action::Send(Request::GetMcpPrompt { server, name, args }) => {
            assert_eq!(server, "my_server");
            assert_eq!(name, "review");
            assert_eq!(args.get("pr"), Some(&"100".to_string()));
            assert_eq!(args.get("branch"), Some(&"main".to_string()));
            assert_eq!(args.get("verbose"), Some(&"true".to_string()));
            assert!(!args.contains_key("positional_token"));
        }
        other => panic!("expected Send(GetMcpPrompt), got {other:?}"),
    }

    commands::clear_dynamic_commands();
}

#[test]
fn test_plugin_command_registration_and_execution() {
    let _guard = TEST_MUTEX.lock().unwrap();
    commands::clear_dynamic_commands();
    let mut state = make_test_state();

    let plugin = PluginInfo {
        name: "test_plugin".into(),
        version: "1.0.0".into(),
        kind: "lua".into(),
        tools: vec![],
        commands: vec!["format_code".into()],
        error: None,
        loaded: true,
        ..PluginInfo::default()
    };
    commands::register_plugins(std::slice::from_ref(&plugin));
    state.plugins.push(plugin);

    // 1. Registered in commands
    let all = commands::all_commands();
    assert!(all.iter().any(|c| c.name == "format_code"));

    // 2. Matching
    let matches = commands::matching("format");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].name, "format_code");

    // 3. Execution sends RunPluginCommand
    let actions = commands::execute(&mut state, "/format_code --style=compact src/main.rs");
    assert_eq!(actions.len(), 1);
    match &actions[0] {
        crate::keys::Action::Send(Request::RunPluginCommand { name, args }) => {
            assert_eq!(name, "format_code");
            assert_eq!(args, "--style=compact src/main.rs");
        }
        other => panic!("expected Send(RunPluginCommand), got {other:?}"),
    }

    commands::clear_dynamic_commands();
}

#[test]
fn test_login_command_registration_and_execution() {
    let mut state = make_test_state();

    // 1. Registered in commands
    let all = commands::all_commands();
    let login_cmd = all
        .iter()
        .find(|c| c.name == "login")
        .expect("login command exists");
    assert_eq!(login_cmd.usage, "/login");
    assert_eq!(login_cmd.help, "sign in to a model provider");
    assert_eq!(login_cmd.arg_hint, "[provider]");

    // 2. Matching
    let matches = commands::matching("log");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].name, "login");

    // 3. Execution without argument: opens the model palette and asks for
    //    the catalog and the auth status it groups by.
    let actions = commands::execute(&mut state, "/login");
    assert_eq!(
        actions,
        vec![
            crate::keys::Action::Send(Request::ListModels),
            crate::keys::Action::Send(Request::ListAuth),
        ]
    );
    assert!(matches!(
        state.focus,
        crate::state::Focus::Overlay(crate::state::Overlay::ModelPalette { .. })
    ));

    // 4. Execution with argument: sends Request::Login { provider }
    state.focus = crate::state::Focus::Normal;
    let actions = commands::execute(&mut state, "/login devin");
    assert_eq!(
        actions,
        vec![crate::keys::Action::Send(Request::Login {
            provider: "devin".into(),
        })]
    );
    assert_eq!(state.focus, crate::state::Focus::Normal);
}

#[test]
fn test_mcp_invalid_format_pushes_notice() {
    let mut state = make_test_state();
    let initial_cell_count = state.transcript.cells.len();

    let actions = commands::execute(&mut state, "/mcp:malformed");
    assert!(actions.is_empty());
    assert!(state.transcript.cells.len() > initial_cell_count);
}

fn attached_meta() -> pled_harness_types::SessionMeta {
    pled_harness_types::SessionMeta {
        name: Some("old".into()),
        created_at_ms: 1,
        updated_at_ms: 1,
        effort: pled_harness_types::Effort::Max,
        mode: pled_harness_types::Mode::Plan,
        ..pled_harness_types::SessionMeta::new(
            pled_harness_types::SessionId::new("ses_old"),
            std::path::PathBuf::from("/work/project"),
            pled_harness_types::ModelRoute::new("prov", "model-x"),
        )
    }
}

#[test]
fn clear_asks_the_daemon_and_leaves_the_view_until_it_answers() {
    let mut state = make_test_state();
    state.meta = Some(attached_meta());
    commands::execute(&mut state, "/mcp:malformed");
    let cells = state.transcript.cells.len();
    assert!(cells > 0);

    let actions = commands::execute(&mut state, "/clear");

    assert_eq!(actions, vec![Action::Send(Request::ClearContext)]);
    assert_eq!(
        state.transcript.cells.len(),
        cells,
        "a refused clear must find the transcript where it was"
    );
}

#[test]
fn new_attaches_a_fresh_session_with_the_current_settings() {
    let mut state = make_test_state();
    state.meta = Some(attached_meta());

    let actions = commands::execute(&mut state, "/new");

    let expected = pled_harness_types::Attach::New {
        cwd: std::path::PathBuf::from("/work/project"),
        model: Some(pled_harness_types::ModelRoute::new("prov", "model-x")),
        effort: Some(pled_harness_types::Effort::Max),
        mode: Some(pled_harness_types::Mode::Plan),
    };
    assert_eq!(
        actions,
        vec![Action::SwitchSession {
            attach: expected.clone()
        }]
    );
    assert_eq!(
        state.pending_attach.as_ref().map(|p| p.attach.clone()),
        Some(expected)
    );
    assert!(state.meta.is_none(), "the old session is left, not closed");
    assert!(commands::find_command("new").is_some());
}

/// The last notice in the transcript: (level, text).
fn last_notice(state: &AppState) -> (pled_harness_types::ToastLevel, String) {
    state
        .transcript
        .cells
        .iter()
        .rev()
        .find_map(|c| {
            if let crate::state::CellKind::Item(pled_harness_types::TranscriptKind::Notice {
                level,
                text,
            }) = &c.kind
            {
                Some((*level, text.clone()))
            } else {
                None
            }
        })
        .expect("a notice")
}

#[test]
fn theme_command_shows_override_warnings_before_success() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_state();
    state.paths = pled_harness_config::Paths::under(dir.path());
    state
        .config
        .theme
        .overrides
        .insert("accent".into(), "wrong-color".into());
    commands::execute(&mut state, "/theme nord");
    assert!(state.transcript.cells.iter().any(|cell| matches!(
        &cell.kind, crate::state::CellKind::Item(pled_harness_types::TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Warn, text,
        }) if text.contains("wrong-color") && text.contains("accent")
    )));
    assert_eq!(
        last_notice(&state).0,
        pled_harness_types::ToastLevel::Success
    );
}

/// B16: a theme name that is neither builtin nor a user theme is refused —
/// nothing is applied, persisted, or reported as set.
#[test]
fn test_theme_typo_is_refused_and_not_persisted() {
    let root = std::env::temp_dir().join(format!("pled-b16-{}", std::process::id()));
    let mut state = make_test_state();
    state.paths = pled_harness_config::Paths::under(&root);
    let before = state.config.theme.name.clone();
    commands::execute(&mut state, "/theme no-such-theme");
    assert_eq!(state.config.theme.name, before);
    assert!(!state.paths.config_file.exists());
    let (level, text) = last_notice(&state);
    assert_eq!(level, pled_harness_types::ToastLevel::Warn);
    assert!(text.contains("Unknown theme 'no-such-theme'"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

/// B18: the valid list comes from `Effort::ALL`, so `xhigh` is in it.
#[test]
fn test_invalid_effort_lists_every_level() {
    let mut state = make_test_state();
    commands::execute(&mut state, "/effort bogus");
    let (_, text) = last_notice(&state);
    assert!(text.ends_with("low, medium, high, xhigh, max"), "{text}");
}

/// B20: a command's notice is the answer to what the user just typed; a
/// reader scrolled up is brought down to it.
#[test]
fn test_command_notice_scrolls_into_view() {
    let mut state = make_test_state();
    state.transcript.scroll_from_bottom = 7;
    commands::execute(&mut state, "/no-such-command");
    assert_eq!(state.transcript.scroll_from_bottom, 0);
}

/// `/model <route>` refuses what the palette would not offer: a route the
/// catalog classifies as embedding or image never becomes the chat model.
#[test]
fn test_model_command_refuses_a_non_chat_route() {
    let mut state = make_test_state();
    state.models = vec![pled_harness_types::ModelInfo {
        route: pled_harness_types::ModelRoute::new("p", "text-embedding-3"),
        display_name: "text-embedding-3".into(),
        kind: pled_harness_types::ModelKind::Embedding,
        ..Default::default()
    }];
    let actions = commands::execute(&mut state, "/model p/text-embedding-3");
    assert!(actions.is_empty(), "{actions:?}");
    let (level, text) = last_notice(&state);
    assert_eq!(level, pled_harness_types::ToastLevel::Warn);
    assert!(text.contains("not a chat model"), "{text}");
}

fn user_message(text: &str) -> Action {
    Action::Send(Request::UserMessage {
        text: text.into(),
        images: Vec::new(),
        message_id: None,
        attachments: Vec::new(),
    })
}

/// #18: a line that starts with a path is a message, not a command.
#[test]
fn a_leading_path_is_sent_as_a_message() {
    let mut state = make_test_state();
    let line = "/tmp/build.log shows a linker error, fix it";
    assert_eq!(
        commands::execute(&mut state, line),
        vec![user_message(line)]
    );
    assert_eq!(
        commands::execute(&mut state, "/ what does this do?"),
        vec![user_message("/ what does this do?")]
    );
}

/// #18: an unknown command name keeps the draft: it goes back into the input.
#[test]
fn an_unknown_command_goes_back_into_the_prompt() {
    let mut state = make_test_state();
    let actions = commands::execute(&mut state, "/modle gpt-5");
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(state.input.text, "/modle gpt-5");
    let (level, text) = last_notice(&state);
    assert_eq!(level, pled_harness_types::ToastLevel::Warn);
    assert!(text.contains("Unknown command: /modle"), "{text}");
}

/// #14: the session's skills run as `/<name> [task]` and are listed, but a
/// skill never shadows a built-in.
#[test]
fn skills_run_as_slash_commands() {
    let _guard = TEST_MUTEX.lock().unwrap();
    commands::clear_dynamic_commands();
    let mut state = make_test_state();
    commands::register_skills(&[
        pled_harness_types::SkillInfo {
            name: "review-pr".into(),
            description: "Review a pull request".into(),
        },
        pled_harness_types::SkillInfo {
            name: "model".into(),
            description: "shadow attempt".into(),
        },
        pled_harness_types::SkillInfo {
            name: "two words".into(),
            description: String::new(),
        },
    ]);

    let listed = commands::find_command("review-pr").expect("listed");
    assert_eq!(listed.help, "skill: Review a pull request");
    assert_eq!(
        commands::all_commands()
            .iter()
            .filter(|c| c.name == "model")
            .count(),
        1
    );
    assert!(commands::find_command("two words").is_none());

    let actions = commands::execute(&mut state, "/review-pr 42\nfocus on tests");
    assert_eq!(
        actions,
        vec![user_message(
            "Use the skill tool to load the \"review-pr\" skill, then follow it.\n\n42\nfocus on tests"
        )]
    );

    commands::clear_dynamic_commands();
    assert!(commands::find_command("review-pr").is_none());
}

#[test]
fn remote_asks_for_a_pairing_offer_and_prints_the_answer_into_the_transcript() {
    let mut state = make_test_state();
    // No status known yet: it is asked for first.
    let actions = commands::execute(&mut state, "/remote");
    assert!(
        matches!(actions.as_slice(), [Action::Send(Request::RemoteStatus)]),
        "{actions:?}"
    );
    assert!(state.core.remote_announce);
    // With remote control on and the relay link up, the offer is asked for.
    state.core.remote_status = Some(Box::new(pled_harness_types::RemoteStatus {
        enabled: true,
        link: pled_harness_types::RemoteLinkState::Connected,
        relay_url: "wss://relay.example/v1/relay".into(),
        room_id: None,
        detail: None,
        devices: Vec::new(),
        pairing_expires_at: None,
    }));
    let actions = commands::execute(&mut state, "/remote");
    assert!(
        matches!(
            actions.as_slice(),
            [Action::Send(Request::RemoteStartPairing)]
        ),
        "{actions:?}"
    );

    let cells = state.core.transcript.cells.len();
    state
        .core
        .apply_remote_pairing(Box::new(pled_harness_types::RemotePairing {
            relay_url: "wss://relay.example/v1/relay".into(),
            room_id: "room".into(),
            host_key: "host".into(),
            secret: "secret".into(),
            expires_at: 1,
            code: "pled://pair/1/AAAA".into(),
        }));
    assert_eq!(state.core.transcript.cells.len(), cells + 1);
    assert!(commands::find_command("remote").is_some());
}
