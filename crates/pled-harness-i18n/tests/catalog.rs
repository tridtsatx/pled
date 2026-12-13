//! The message files and the code that uses them stay consistent: Russian covers English with
//! the same placeables, every `t!("key")` in the workspace exists, and its arguments are the
//! ones the English text uses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pled_harness_i18n::catalog::{embedded_sources, message_variables, raw_entries};
use pled_harness_i18n::{Arg, Localizer, UserFiles};
use regex::Regex;

/// English messages Russian may leave untranslated on purpose (the text is the same word in
/// both languages and a copy would only drift). Keep it empty unless there is a reason.
const ALLOWED_MISSING_IN_RU: &[&str] = &[];

/// Messages whose Russian text is, correctly, the English one (product or protocol names).
const SAME_AS_ENGLISH_OK: &[&str] = &[
    "registry-group-fusion",
    "registry-group-mcp",
    "registry-group-dns",
    "cli-i18n-list-row",
    // A column name that is the same technical term in both languages.
    "cli-remote-devices-col-id",
    // Placeables only: `{ $product }: { $line }`, the same in both languages.
    "shell-window-title",
    "shell-sidebar-daemon-version",
    // Developer jargon Russian developers write in English (daemon, skills, diff, commit,
    // worktree, tokens, prompt, vision), plus feature and mode names that are also config
    // values (Remote, Shell, Build/Auto/Plan/Bypass, Frontier/Standard/Flash/Nano) and the
    // benchmark index names of the catalog they come from.
    "app-cmd-skill-desc",
    "app-activity-thinking-tokens",
    "app-instructions-file",
    "cli-setup-item-api-key",
    "composer-mode-build",
    "composer-mode-auto",
    "composer-mode-plan",
    "composer-mode-bypass",
    "composer-menu-chip-skill",
    "overlay-models-tier-frontier",
    "overlay-models-tier-standard",
    "overlay-models-tier-flash",
    "overlay-models-tier-nano",
    "overlay-models-filter-vision",
    "overlay-models-kind-embedding",
    "overlay-models-kind-rerank",
    "overlay-models-kind-section-embedding",
    "overlay-models-kind-section-rerank",
    "overlay-models-metric-tps",
    "overlay-models-chip-vision",
    "overlay-models-unit-tps",
    "overlay-models-bench-coding",
    "overlay-models-bench-intelligence",
    "overlay-models-bench-agentic",
    "overlay-palette-category-skills",
    "overlay-palette-badge-skill",
    "overlay-peek-tokens",
    "settings-dynamic-group-daemon",
    "settings-disk-category-skills",
    "settings-profiles-label-system-prompt",
    "registry-value-profiles-edit-str-replace",
    "settings-context-kind-system",
    "shell-rail-kv-tokens",
    "transcript-working-tokens",
    "transcript-diff-title",
    "registry-tab-shell",
    "registry-tab-remote",
    "registry-tab-sandbox",
    "registry-group-toolchains",
    "registry-sandbox-presets-rust-label",
    "registry-sandbox-presets-node-label",
    "registry-sandbox-presets-python-label",
    "registry-sandbox-presets-go-label",
    "registry-sandbox-presets-java-label",
    "registry-group-daemon",
    "registry-group-skills",
    "registry-ui-fusion-label",
    "tui-menu-title-skills",
    "tui-menu-enter-diff",
    "tui-menu-field-diff",
    "tui-menu-field-prompts",
    "tui-menu-root-skills",
    "tui-menu-import-kind-skill",
    "tui-menu-title-remote",
    "tui-menu-root-remote",
    "tui-models-cap-vision",
    "tui-models-kind-embedding",
    "tui-models-kind-rerank",
    "tui-history-kind-prompt",
    "tui-history-kind-prompts",
    "tui-panel-file-worktree",
    "tui-panel-commit",
    "tui-rail-session-tokens",
    "tui-mode-name-build",
    "tui-mode-name-auto",
    "tui-mode-name-plan",
    "tui-mode-name-bypass",
    "tui-status-context",
    "tui-status-tokens",
    // The product name and its version: `Pled Harness { $version }`.
    "installer-title-install",
];

fn variables_of(code: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut all = BTreeMap::new();
    for (area, source) in embedded_sources(code) {
        for (id, vars) in message_variables(source) {
            assert!(
                all.insert(id.clone(), vars).is_none(),
                "{code}/{area}.ftl repeats the id {id}"
            );
        }
    }
    all
}

#[test]
fn embedded_files_parse_without_errors_or_duplicate_ids() {
    for code in ["en", "ru"] {
        let (_, report) = Localizer::load(code, &UserFiles::default());
        assert!(
            report.syntax_errors.is_empty(),
            "{code}: {:?}",
            report.syntax_errors
        );
        assert!(
            report.duplicates.is_empty(),
            "{code}: {:?}",
            report.duplicates
        );
    }
}

#[test]
fn every_english_message_exists_in_russian() {
    let en = variables_of("en");
    let ru = variables_of("ru");
    let missing: Vec<&String> = en
        .keys()
        .filter(|k| !ru.contains_key(*k) && !ALLOWED_MISSING_IN_RU.contains(&k.as_str()))
        .collect();
    assert!(missing.is_empty(), "missing in ru: {missing:#?}");
}

#[test]
fn russian_has_no_message_english_lacks() {
    let en = variables_of("en");
    let extra: Vec<String> = variables_of("ru")
        .into_keys()
        .filter(|k| !en.contains_key(k))
        .collect();
    assert!(extra.is_empty(), "only in ru: {extra:#?}");
}

#[test]
fn russian_uses_the_same_placeables_as_english() {
    let en = variables_of("en");
    let ru = variables_of("ru");
    for (id, vars) in &ru {
        if let Some(english) = en.get(id) {
            assert_eq!(vars, english, "placeables of {id} differ between en and ru");
        }
    }
}

#[test]
fn ids_are_lowercase_words_joined_by_hyphens() {
    let shape = Regex::new(r"^[a-z][a-z0-9]*(-[a-z0-9]+)*$").expect("regex");
    for code in ["en", "ru"] {
        for id in variables_of(code).keys() {
            assert!(shape.is_match(id), "{code}: bad id {id}");
        }
    }
}

#[test]
fn english_files_hold_no_cyrillic_and_russian_ones_hold_some() {
    let cyrillic = |s: &str| s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
    for (area, source) in embedded_sources("en") {
        let leaked: Vec<&str> = source.lines().filter(|l| cyrillic(l)).collect();
        assert!(leaked.is_empty(), "en/{area}.ftl has Cyrillic: {leaked:?}");
    }
    // An untranslated copy would pass every other test; a message with text must differ.
    let en: BTreeMap<_, _> = embedded_sources("en")
        .iter()
        .flat_map(|(_, s)| raw_entries(s))
        .map(|e| (e.id, e.text))
        .collect();
    for (_, source) in embedded_sources("ru") {
        for entry in raw_entries(source) {
            if let Some(english) = en.get(&entry.id)
                && !SAME_AS_ENGLISH_OK.contains(&entry.id.as_str())
            {
                let body = |t: &str| {
                    t.lines()
                        .filter(|l| !l.starts_with('#'))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                assert_ne!(
                    body(english),
                    body(&entry.text),
                    "{} is copied from English",
                    entry.id
                );
            }
        }
    }
}

#[test]
fn russian_plural_forms_are_selected_by_count() {
    let (ru, _) = Localizer::load("ru", &UserFiles::default());
    let pick = |n: u32| {
        ru.get("tui-footer-agents-done", &[("count", Arg::from(n))])
            .expect("message")
    };
    assert_eq!(pick(1), "1 агент закончил");
    assert_eq!(pick(2), "2 агента закончили");
    assert_eq!(pick(5), "5 агентов закончили");
    assert_eq!(pick(11), "11 агентов закончили");
    assert_eq!(pick(21), "21 агент закончил");
    assert_eq!(pick(22), "22 агента закончили");
    assert_eq!(pick(0), "0 агентов закончили");
}

#[test]
fn english_plural_forms_are_selected_by_count() {
    let en = Localizer::builtin();
    let pick = |n: u32| {
        en.get("tui-footer-agents-done", &[("count", Arg::from(n))])
            .expect("message")
    };
    assert_eq!(pick(1), "1 agent done");
    assert_eq!(pick(2), "2 agents done");
}

// ---- the sources

fn workspace_crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Production sources of every crate but this one: tests may use made-up keys.
fn production_sources() -> Vec<PathBuf> {
    let mut all = Vec::new();
    for krate in std::fs::read_dir(workspace_crates())
        .expect("crates dir")
        .flatten()
    {
        if krate.file_name() == "pled-harness-i18n" {
            continue;
        }
        rust_sources(&krate.path().join("src"), &mut all);
    }
    all.retain(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        !name.ends_with("_tests.rs") && name != "tests.rs"
    });
    all.sort();
    all
}

/// A use of a message in the code: its key and the argument names given with it.
#[derive(Debug)]
struct Use {
    file: PathBuf,
    key: String,
    args: Option<BTreeSet<String>>,
}

fn arg_names(body: &str, name: &Regex) -> BTreeSet<String> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    let mut segments = vec![String::new()];
    for c in body.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
        } else {
            match c {
                '"' => in_str = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    segments.push(String::new());
                    continue;
                }
                _ => {}
            }
        }
        if let Some(last) = segments.last_mut() {
            last.push(c);
        }
    }
    segments
        .iter()
        .skip(1)
        .filter_map(|s| name.captures(s).map(|c| c[1].to_owned()))
        .collect()
}

fn uses_in(file: &Path, source: &str) -> Vec<Use> {
    let call = Regex::new(r#"\b(t|key|tr|tr_args)!?\(\s*"([^"\\]+)""#).expect("regex");
    let name = Regex::new(r"^\s*([a-z_][a-z0-9_]*)\s*=[^=]").expect("regex");
    let mut out = Vec::new();
    for caps in call.captures_iter(source) {
        let whole = caps.get(0).expect("match");
        // `t(`/`key(` without a bang are ordinary functions, not message uses.
        let text = whole.as_str();
        let callee = &caps[1];
        let is_macro = text.contains('!');
        if matches!(callee, "t" | "key") && !is_macro {
            continue;
        }
        if matches!(callee, "tr" | "tr_args") && is_macro {
            continue;
        }
        // A comment line is documentation, not a use.
        let line_start = source[..whole.start()].rfind('\n').map_or(0, |i| i + 1);
        if source[line_start..whole.start()]
            .trim_start()
            .starts_with("//")
        {
            continue;
        }
        let args = (callee == "t").then(|| {
            let open = whole.start() + text.find('(').expect("paren") + 1;
            let mut depth = 1;
            let mut end = source.len();
            let mut in_str = false;
            let mut escaped = false;
            for (i, c) in source[open..].char_indices() {
                if in_str {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        in_str = false;
                    }
                    continue;
                }
                match c {
                    '"' => in_str = true,
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            arg_names(&source[open..end], &name)
        });
        out.push(Use {
            file: file.to_owned(),
            key: caps[2].to_owned(),
            args,
        });
    }
    out
}

#[test]
fn every_key_used_in_the_code_exists_in_english_with_matching_arguments() {
    let english = variables_of("en");
    let mut problems = Vec::new();
    let mut checked = 0;
    for file in production_sources() {
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        for usage in uses_in(&file, &source) {
            checked += 1;
            let rel = usage
                .file
                .strip_prefix(workspace_crates())
                .unwrap_or(&usage.file)
                .display()
                .to_string();
            match english.get(&usage.key) {
                None => problems.push(format!("{rel}: no English message `{}`", usage.key)),
                Some(vars) => {
                    if let Some(args) = &usage.args
                        && args != vars
                    {
                        problems.push(format!(
                            "{rel}: `{}` is given {args:?} but its text uses {vars:?}",
                            usage.key
                        ));
                    }
                }
            }
        }
    }
    assert!(
        checked > 0,
        "the scan found no t!() use at all: the pattern is broken"
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_scanner_reads_arguments_and_skips_comments() {
    let source = r#"
        // t!("commented-out")
        let a = t!("one-key");
        let b = pled_harness_i18n::t!("two-keys", count = items.len(), name = format!("{}", x));
        let c = key!("table-key");
        let d = tr("dynamic-ok");
    "#;
    let found = uses_in(Path::new("x.rs"), source);
    let summary: Vec<(String, Option<Vec<String>>)> = found
        .into_iter()
        .map(|u| (u.key, u.args.map(|a| a.into_iter().collect())))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("one-key".to_owned(), Some(vec![])),
            (
                "two-keys".to_owned(),
                Some(vec!["count".to_owned(), "name".to_owned()])
            ),
            ("table-key".to_owned(), None),
            ("dynamic-ok".to_owned(), None),
        ]
    );
}
