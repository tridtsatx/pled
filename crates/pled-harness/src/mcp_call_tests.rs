use clap::Parser;
use serde_json::json;

use super::*;
use crate::cli::{Cli, Command, McpAction};

fn mcp(args: &[&str]) -> Option<McpAction> {
    let mut argv = vec!["pled", "mcp"];
    argv.extend_from_slice(args);
    match Cli::try_parse_from(argv).expect("parses").command {
        Some(Command::Mcp { action }) => action,
        other => panic!("not an mcp command: {other:?}"),
    }
}

#[test]
fn the_three_operations_parse() {
    assert_eq!(mcp(&["list"]), Some(McpAction::List));
    assert_eq!(
        mcp(&["describe", "github"]),
        Some(McpAction::Describe {
            server: "github".into(),
            tool: None
        })
    );
    assert_eq!(
        mcp(&["describe", "github", "create_issue"]),
        Some(McpAction::Describe {
            server: "github".into(),
            tool: Some("create_issue".into())
        })
    );
    assert_eq!(
        mcp(&["call", "gh", "create", "--json", r#"{"a":1}"#]),
        Some(McpAction::Call {
            server: "gh".into(),
            tool: "create".into(),
            json: Some(r#"{"a":1}"#.into())
        })
    );
    assert_eq!(
        mcp(&["call", "gh", "create"]),
        Some(McpAction::Call {
            server: "gh".into(),
            tool: "create".into(),
            json: None
        })
    );
    assert!(Cli::try_parse_from(["pled", "mcp", "call", "gh"]).is_err());
}

#[test]
fn the_json_flag_beats_stdin_and_either_may_be_absent() {
    assert_eq!(
        call_args(Some(r#"{"a":1}"#), Some(r#"{"b":2}"#.into())).unwrap(),
        json!({"a": 1})
    );
    assert_eq!(
        call_args(None, Some("{\"b\": 2}\n".into())).unwrap(),
        json!({"b": 2})
    );
    assert_eq!(call_args(None, None).unwrap(), json!({}));
    assert_eq!(call_args(None, Some("  \n".into())).unwrap(), json!({}));
}

#[test]
fn arguments_that_are_not_an_object_are_refused_before_any_request() {
    for bad in ["[1]", "\"s\"", "3", "{oops", "null"] {
        assert!(call_args(Some(bad), None).is_err(), "{bad}");
    }
}

#[test]
fn oversized_arguments_are_refused() {
    let big = json!({"x": "y".repeat(MCP_CLI_ARGS_MAX_BYTES)}).to_string();
    let err = call_args(None, Some(big)).unwrap_err().to_string();
    assert!(err.contains("exceed"), "{err}");
}

#[test]
fn the_session_comes_from_the_environment_variables() {
    assert_eq!(SessionEnv::from_vars(None, None), None);
    assert_eq!(
        SessionEnv::from_vars(Some("/s".into()), Some("  ".into())),
        None
    );
    let env = SessionEnv::from_vars(Some("/run/p/daemon.sock".into()), Some("ses_1".into()))
        .expect("session");
    assert_eq!(env.session.as_str(), "ses_1");
    assert_eq!(env.socket, Some(PathBuf::from("/run/p/daemon.sock")));
    let no_socket = SessionEnv::from_vars(Some("".into()), Some("ses_1".into())).unwrap();
    assert_eq!(no_socket.socket, None);
}

#[test]
fn a_text_without_a_final_newline_gets_one() {
    assert_eq!(with_newline("a"), "a\n");
    assert_eq!(with_newline("a\n"), "a\n");
    assert_eq!(with_newline(""), "");
}
