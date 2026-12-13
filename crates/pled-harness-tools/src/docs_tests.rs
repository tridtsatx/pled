//! `pled://docs` grammar, size bounds and drift checks. The drift checks are
//! generic over every doc, so they bind whatever the doc bodies say.

use std::collections::HashSet;

use pled_harness_config::registry;
use pled_harness_types::WebConfig;
use regex::Regex;
use serde_json::Value;

use super::*;
use crate::builtin::builtin_tools;

const BODY_MAX: usize = 4_000;
const INDEX_MAX: usize = 1_200;
const SECTION_MAX: usize = 4_000;
const SETTINGS_ROOT_MAX: usize = 2_500;
// Includes the sandbox page and the lazy `tools` guide instead of a per-request inventory.
const HAND_WRITTEN_MAX: usize = 45_000;

fn invalid_message(url: &str) -> String {
    match resolve(url) {
        Err(ToolError::InvalidInput(message)) => message,
        other => panic!("{url}: expected InvalidInput, got {other:?}"),
    }
}

fn hand_written() -> impl Iterator<Item = (&'static str, &'static str)> {
    DOCS.iter().filter_map(|doc| match doc.body {
        Body::File(body) => Some((doc.name, body)),
        Body::Settings => None,
    })
}

/// Every text the model can be served or pointed at: the docs, the generated
/// settings pages and `read.md`.
fn corpus() -> Vec<(String, String)> {
    let mut out = vec![
        ("index".to_string(), index()),
        ("settings".to_string(), settings_root()),
        (
            "prompts/read.md".to_string(),
            include_str!("prompts/read.md").to_string(),
        ),
    ];
    for (name, body) in hand_written() {
        out.push((name.to_string(), body.to_string()));
    }
    for (section, _) in sections() {
        let page = settings_section(section).expect("listed section renders");
        out.push((format!("settings/{section}"), page));
    }
    out
}

/// The contents of every single-line backticked span.
fn spans(text: &str) -> Vec<&str> {
    let re = Regex::new(r"`([^`\n]+)`").expect("regex");
    re.captures_iter(text)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .collect()
}

#[test]
fn root_and_slash_are_the_index_listing_every_doc() {
    let index = resolve("pled://docs").expect("index");
    assert_eq!(resolve("pled://docs/").expect("index"), index);
    for name in names() {
        assert!(index.contains(&format!("- {name} — ")), "{name} missing");
    }
}

#[test]
fn a_doc_resolves_with_or_without_md() {
    let body = resolve("pled://docs/subagents").expect("doc");
    assert!(body.starts_with("# "), "{body}");
    assert_eq!(resolve("pled://docs/subagents.md").expect("doc .md"), body);
}

#[test]
fn unknown_names_list_every_doc() {
    for url in [
        "pled://docs/nope",
        "pled://docs/Subagents",
        "pled://docs/../etc/passwd",
        "pled://docs/sub%61gents",
    ] {
        let message = invalid_message(url);
        assert!(message.starts_with("unknown pled doc '"), "{message}");
        assert!(
            message.contains(&names().collect::<Vec<_>>().join(", ")),
            "{message}"
        );
    }
}

#[test]
fn an_overlong_name_is_echoed_bounded() {
    let url = format!("pled://docs/{}", "x".repeat(10_000));
    assert!(invalid_message(&url).len() < 400);
}

#[test]
fn settings_sections_resolve_and_unknown_ones_list_the_sections() {
    let ui = resolve("pled://docs/settings/ui").expect("ui");
    assert!(ui.contains("`ui.auto_copy`"), "{ui}");
    assert_eq!(resolve("pled://docs/settings/ui.md").expect("ui.md"), ui);
    let message = invalid_message("pled://docs/settings/nope");
    assert!(message.contains("sections: "), "{message}");
    assert!(message.contains("agents"), "{message}");
    assert!(invalid_message("pled://docs/settings/").contains("unknown settings section"));
}

#[test]
fn only_settings_has_sub_pages() {
    assert!(invalid_message("pled://docs/subagents/x").contains("has no sub-pages"));
}

#[test]
fn a_non_docs_url_is_refused() {
    assert!(invalid_message("/etc/passwd").contains("not a pled doc URL"));
}

#[test]
fn settings_root_lists_sections_and_every_collection_key() {
    let root = resolve("pled://docs/settings").expect("root");
    for (section, count) in sections() {
        assert!(
            root.contains(&format!("- {section} ({count})")),
            "{section}"
        );
    }
    for key in registry::SKIP_LIST {
        let doc = collection_doc(key).unwrap_or_else(|| panic!("{key}: no doc covers it"));
        assert!(names().any(|name| name == doc), "{key} → {doc}");
        assert!(
            root.contains(&format!("`{key}` — see pled://docs/{doc}")),
            "{key}"
        );
    }
}

#[test]
fn doc_names_are_unique_and_grammatical() {
    let re = Regex::new(r"^[a-z0-9-]+$").expect("regex");
    let mut seen = HashSet::new();
    for name in names() {
        assert!(re.is_match(name), "{name}");
        assert!(seen.insert(name), "{name} twice");
    }
    assert_eq!(seen.len(), 14);
}

#[test]
fn sizes_stay_bounded() {
    let mut total = 0;
    for (name, body) in hand_written() {
        assert!(body.starts_with("# "), "{name}: starts with its title");
        assert!(body.len() <= BODY_MAX, "{name}: {} bytes", body.len());
        total += body.len();
    }
    total += SETTINGS_HEAD.len();
    assert!(
        total <= HAND_WRITTEN_MAX,
        "hand-written docs: {total} bytes"
    );
    assert!(index().len() <= INDEX_MAX, "index: {} bytes", index().len());
    let root = settings_root();
    assert!(
        root.len() <= SETTINGS_ROOT_MAX,
        "settings: {} bytes",
        root.len()
    );
    for (section, _) in sections() {
        let page = settings_section(section).expect("section");
        assert!(page.len() <= SECTION_MAX, "{section}: {} bytes", page.len());
    }
}

/// `pled://docs…` links that do not resolve.
fn dead_links(text: &str) -> Vec<String> {
    let re =
        Regex::new(r"pled://docs(?:/(?:[a-z0-9-]+(?:/[a-z0-9-]+)?(?:\.md)?)?)?").expect("regex");
    re.find_iter(text)
        .map(|link| link.as_str())
        .filter(|link| resolve(link).is_err())
        .map(str::to_string)
        .collect()
}

/// Backticked dotted keys under a registry section that are not settings.
/// File names need their directory (`.pled/memory.db`) so they are not taken
/// for keys.
fn unknown_keys(text: &str) -> Vec<String> {
    let key = Regex::new(r"^[a-z0-9_]+(?:\.[a-z0-9_]+)+$").expect("regex");
    let sections: HashSet<&str> = sections().into_iter().map(|(name, _)| name).collect();
    spans(text)
        .into_iter()
        .filter(|span| key.is_match(span))
        .filter(|span| sections.contains(span.split('.').next().unwrap_or(span)))
        .filter(|span| registry::find_entry(span).is_none() && !registry::SKIP_LIST.contains(span))
        .map(str::to_string)
        .collect()
}

/// `` `agent spawn` ``-style spans whose action is not in that tool's schema
/// enum, read from the live registry so new actions need no edit here.
fn unknown_actions(text: &str) -> Vec<String> {
    let registry = builtin_tools(&WebConfig::default());
    let word = Regex::new(r"^[a-z_]+$").expect("regex");
    let mut out = Vec::new();
    for span in spans(text) {
        let mut words = span.split_whitespace();
        let (Some(tool), Some(action)) = (words.next(), words.next()) else {
            continue;
        };
        let Some(tool_impl) = registry.get(tool) else {
            continue;
        };
        let schema: Value = tool_impl.schema();
        let Some(actions) = schema["properties"]["action"]["enum"].as_array() else {
            continue;
        };
        if word.is_match(action) && !actions.iter().any(|a| a.as_str() == Some(action)) {
            out.push(span.to_string());
        }
    }
    out
}

/// "the `name` tool" naming a tool Pled Harness does not have.
fn unknown_tools(text: &str) -> Vec<String> {
    let registry = builtin_tools(&WebConfig::default());
    let mut tools: HashSet<String> = registry.names().map(str::to_string).collect();
    // Registered by the daemon next to the built-ins, from the discovered skills.
    tools.insert(crate::builtin::skill::NAME.to_string());
    tools.insert(crate::builtin::skill_search::NAME.to_string());
    let re = Regex::new(r"`([a-z_]+)` tools?\b").expect("regex");
    re.captures_iter(text)
        .filter_map(|caps| caps.get(1))
        .map(|m| m.as_str())
        .filter(|name| !tools.contains(*name))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_corpus_has_no_drift() {
    for (label, text) in corpus() {
        assert_eq!(
            dead_links(&text),
            Vec::<String>::new(),
            "{label}: dead links"
        );
        assert_eq!(
            unknown_keys(&text),
            Vec::<String>::new(),
            "{label}: not settings"
        );
        assert_eq!(
            unknown_actions(&text),
            Vec::<String>::new(),
            "{label}: no such action"
        );
        assert_eq!(
            unknown_tools(&text),
            Vec::<String>::new(),
            "{label}: no such tool"
        );
    }
}

#[test]
fn the_drift_checks_catch_drift() {
    let text = "See pled://docs/nope and pled://docs/settings/ui. Set `agents.max_alive`, \
                not `config.toml` or `agents.max_live`. Use `agent explode <id>` or \
                `agent spawn`, `bg wait`, `read pled://docs/plans`. The `teleport` tool and the \
                `edit` tool.";
    assert_eq!(dead_links(text), ["pled://docs/nope"]);
    assert_eq!(unknown_keys(text), ["agents.max_alive"]);
    assert_eq!(unknown_actions(text), ["agent explode <id>", "bg wait"]);
    assert_eq!(unknown_tools(text), ["teleport"]);
}
