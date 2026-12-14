use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_types::WebConfig;
use serde_json::{Value, json};

use super::*;
use crate::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, ToolRegistry, builtin_tools};

#[test]
fn a_memory_name_becomes_an_action_with_the_other_arguments_kept() {
    for (old, action) in [
        ("memory_write", "write"),
        ("memory_recall", "recall"),
        ("memory_read", "recall"),
        ("memory_list", "list"),
        ("memory_forget", "forget"),
    ] {
        assert_eq!(replacement(old), Some("memory"), "{old}");
        let input = json!({"scope": "global", "text": "t", "intent": "x"});
        let now = rewrite(old, &input).expect(old);
        assert_eq!(now["action"], action, "{old}");
        assert_eq!(now["scope"], "global");
        assert_eq!(now["text"], "t");
    }
    assert_eq!(rewrite("memory", &json!({})), None);
    assert_eq!(replacement("read"), None);
}

/// Config written for the old names: a rule on `memory_write` covers `memory`; one on a
/// tool that never asked, or on `util`, does not start to cover calls it never covered.
#[test]
fn old_names_in_rules_and_hooks_reach_the_tool_that_replaced_them() {
    assert!(rule_covers("memory_write", "memory"));
    for rule in [
        "memory_read",
        "memory_recall",
        "memory_list",
        "memory_forget",
        "util",
    ] {
        assert!(!rule_covers(rule, "memory"), "{rule}");
        assert!(!rule_covers(rule, "bash"), "{rule}");
    }
    assert!(!rule_covers("memory_write", "bash"));

    assert_eq!(
        old_names("memory", &json!({"action": "write"})),
        ["memory_write"]
    );
    assert_eq!(
        old_names("memory", &json!({"action": "recall"})),
        ["memory_recall", "memory_read"]
    );
    assert!(old_names("memory", &json!({})).is_empty());
    // A plugin hook is told the name it was written for.
    assert_eq!(
        plugin_name("memory", &json!({"action": "write"})),
        "memory_write"
    );
    assert_eq!(
        plugin_name("memory", &json!({"action": "recall"})),
        "memory_recall"
    );
    assert_eq!(plugin_name("memory", &json!({})), "memory");
    assert_eq!(plugin_name("bash", &json!({"command": "ls"})), "bash");
    assert!(old_names("bash", &json!({"command": "ls"})).is_empty());
}

#[test]
fn util_becomes_bash_with_its_command() {
    assert_eq!(replacement("util"), Some("bash"));
    let now = rewrite("util", &json!({"cmd": "wc -l a.rs | sort -n"})).expect("util");
    assert_eq!(now, json!({"command": "wc -l a.rs | sort -n"}));
    // A call that already says `command` keeps it.
    let now = rewrite("util", &json!({"cmd": "a", "command": "b"})).expect("util");
    assert_eq!(now["command"], "b");
}

/// What the model sees: none of the merged names, nor the hidden `multi_edit`; `memory`
/// and `bash` take their place. The hidden tool is still registered, so a call runs.
#[test]
fn the_offered_tool_set_has_none_of_the_old_names() {
    let tools = builtin_tools(&WebConfig::default());
    let offered: Vec<String> = tools.definitions().into_iter().map(|d| d.name).collect();
    for gone in [
        "memory_write",
        "memory_read",
        "memory_recall",
        "memory_list",
        "memory_forget",
        "util",
        "multi_edit",
    ] {
        assert!(
            !offered.iter().any(|name| name == gone),
            "{gone} is offered"
        );
    }
    for now in ["memory", "bash", "edit"] {
        assert!(offered.iter().any(|name| name == now), "{now} is missing");
    }
    assert!(
        tools.get("multi_edit").is_some(),
        "multi_edit stays callable"
    );
    for merged in ["memory_write", "util"] {
        assert!(tools.get(merged).is_none(), "{merged} is still registered");
    }
}

#[test]
fn the_registry_runs_an_old_call_as_the_new_one() {
    let tools = builtin_tools(&WebConfig::default());
    let (name, input) = tools.unwrap_call(
        "memory_write".to_string(),
        json!({"scope": "project", "text": "x"}),
    );
    assert_eq!(
        (name.as_str(), input["action"].as_str()),
        ("memory", Some("write"))
    );
    let (name, input) = tools.unwrap_call("util".to_string(), json!({"cmd": "wc -l a"}));
    assert_eq!(
        (name.as_str(), input["command"].as_str()),
        ("bash", Some("wc -l a"))
    );
    assert_eq!(tools.call_name("memory_list", &json!({})), "memory");
    // Names the registry knows, and ones it never did, are left alone.
    let (name, input) = tools.unwrap_call("memory".to_string(), json!({"action": "list"}));
    assert_eq!(
        (name.as_str(), &input),
        ("memory", &json!({"action": "list"}))
    );
    let (name, _) = tools.unwrap_call("nope".to_string(), json!({}));
    assert_eq!(name, "nope");
}

/// Through the lazy dispatcher too: a model that knew `memory_list` as a line of it.
#[test]
fn a_dispatcher_call_naming_an_old_tool_is_rewritten() {
    let tools = builtin_tools(&WebConfig::default()).with_lazy(["memory", "ls"]);
    let (name, input) = tools.unwrap_call(
        "tool".to_string(),
        json!({"name": "memory_list", "input": {"scope": "global"}}),
    );
    assert_eq!(name, "memory");
    assert_eq!(input, json!({"scope": "global", "action": "list"}));
}

/// A replacement that is not there (disabled) leaves the old call to fail as an unknown
/// tool, instead of being sent somewhere else; a tool registered under an old name (a
/// plugin's own `util`) keeps its calls.
#[test]
fn only_a_registered_replacement_and_an_unclaimed_name_are_rewritten() {
    let no_bash = builtin_tools(&WebConfig::default()).without("bash");
    let (name, _) = no_bash.unwrap_call("util".to_string(), json!({"cmd": "x"}));
    assert_eq!(name, "util");

    struct OwnUtil;
    #[async_trait]
    impl Tool for OwnUtil {
        fn name(&self) -> &str {
            "util"
        }
        fn description(&self) -> &str {
            "a plugin's own tool"
        }
        fn schema(&self) -> Value {
            json!({"type": "object"})
        }
        fn kind(&self) -> ToolKind {
            ToolKind::ReadOnly
        }
        async fn call(&self, _: Value, _: &ToolCtx) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::text("own"))
        }
    }
    let own = builtin_tools(&WebConfig::default()).with(Arc::new(OwnUtil));
    let (name, input) = own.unwrap_call("util".to_string(), json!({"cmd": "x"}));
    assert_eq!((name.as_str(), &input), ("util", &json!({"cmd": "x"})));
}

/// `tools.memory_write.enabled = false` (or `memory_read`, ...) still switches memory
/// off; `util` has no say over `bash`.
#[test]
fn an_old_disabled_name_disables_the_tool_that_replaced_it() {
    let mut tools = builtin_tools(&WebConfig::default());
    tools.apply_disabled(["memory_read".to_string(), "util".to_string()]);
    assert!(tools.get("memory").is_none());
    assert!(tools.get("bash").is_some());
    let mut registry = ToolRegistry::new();
    registry.apply_disabled(["memory_write".to_string()]);
    registry.register(Arc::new(crate::builtin::memory::MemoryTool::default()));
    assert!(
        registry.get("memory").is_none(),
        "a disabled name is not registered later"
    );
}
