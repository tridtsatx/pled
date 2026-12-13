use super::*;
use crate::{Reply, Request, SessionId};

fn round_trip(request: Request) {
    let line = serde_json::to_string(&request).expect("serialize");
    let back: Request = serde_json::from_str(&line).expect("deserialize");
    assert_eq!(back, request, "{line}");
    assert_eq!(back.name(), "mcp_cli");
    assert!(back.validate().is_ok());
}

#[test]
fn every_op_round_trips_through_the_request() {
    let session = SessionId::new("ses_1");
    round_trip(Request::McpCli {
        session: session.clone(),
        op: Box::new(McpCliOp::List),
    });
    round_trip(Request::McpCli {
        session: session.clone(),
        op: Box::new(McpCliOp::Describe {
            server: "github".into(),
            tool: None,
        }),
    });
    round_trip(Request::McpCli {
        session: session.clone(),
        op: Box::new(McpCliOp::Describe {
            server: "github".into(),
            tool: Some("create_issue".into()),
        }),
    });
    round_trip(Request::McpCli {
        session,
        op: Box::new(McpCliOp::Call {
            server: "github".into(),
            tool: "create_issue".into(),
            args: serde_json::json!({"title": "x", "labels": ["a"], "n": 3}),
        }),
    });
}

#[test]
fn the_reply_round_trips() {
    let reply = Reply::McpCli(McpCliReply {
        text: "ok".into(),
        is_error: false,
    });
    let line = serde_json::to_string(&reply).expect("serialize");
    assert_eq!(serde_json::from_str::<Reply>(&line).expect("parse"), reply);
}

#[test]
fn oversized_arguments_and_names_are_refused() {
    let call = |args: serde_json::Value| Request::McpCli {
        session: SessionId::new("ses_1"),
        op: Box::new(McpCliOp::Call {
            server: "s".into(),
            tool: "t".into(),
            args,
        }),
    };
    let big = serde_json::json!({ "x": "y".repeat(MCP_CLI_ARGS_MAX_BYTES) });
    let err = call(big).validate().expect_err("over the cap").to_string();
    assert!(err.contains("mcp tool arguments"), "{err}");

    let long = Request::McpCli {
        session: SessionId::new("ses_1"),
        op: Box::new(McpCliOp::Describe {
            server: "s".repeat(1000),
            tool: None,
        }),
    };
    assert!(long.validate().is_err());
}
