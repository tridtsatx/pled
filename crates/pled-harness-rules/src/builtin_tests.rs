//! Shared helpers for the per-pack false-positive / false-negative tables
//! (`builtin_<pack>_tests.rs`) and checks that hold for every built-in rule.

use std::path::Path;
use std::sync::LazyLock;

use crate::{LoadOptions, Mode, ModeFilter, PACKS, RuleSet, Severity, builtin_rules, scan_added};

static BUILTIN: LazyLock<RuleSet> = LazyLock::new(|| {
    let loaded = RuleSet::load(&LoadOptions {
        builtin: true,
        ..LoadOptions::default()
    });
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    loaded.set
});

pub(crate) fn builtin_set() -> &'static RuleSet {
    &BUILTIN
}

/// Does `rule` fire when `code` is written as a brand-new file at `path`?
pub(crate) fn fires(rule: &str, path: &str, code: &str) -> bool {
    assert!(builtin_set().get(rule).is_some(), "unknown rule {rule}");
    scan_added(
        builtin_set(),
        Path::new(path),
        None,
        code,
        ModeFilter::AfterWrite,
    )
    .findings
    .iter()
    .any(|f| f.rule == rule)
}

pub(crate) fn check_table(rule: &str, path: &str, hits: &[&str], misses: &[&str]) {
    for code in hits {
        assert!(fires(rule, path, code), "{rule} should fire on: {code}");
    }
    for code in misses {
        assert!(!fires(rule, path, code), "{rule} must NOT fire on: {code}");
    }
}

/// `rule` stays quiet on `code` for every path in `paths` (exclusions).
pub(crate) fn check_excluded(rule: &str, code: &str, paths: &[&str]) {
    for path in paths {
        assert!(!fires(rule, path, code), "{rule} must skip {path}");
    }
}

#[test]
fn all_builtins_parse_and_are_unique() {
    let (rules, errors) = builtin_rules();
    assert!(errors.is_empty(), "{errors:?}");
    let mut names: Vec<&str> = rules.iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "duplicate built-in rule names");
    assert_eq!(rules.len(), 59);
    let packs: Vec<&str> = PACKS.iter().map(|p| p.name).collect();
    assert_eq!(packs, ["rust", "typescript", "python", "java", "go"]);
}

/// Built-in regexes compile lazily, so a bad pattern would only show up as a rule
/// that silently never fires. Compile them all here.
#[test]
fn every_builtin_regex_compiles_and_is_ascii_for_identifiers() {
    let (rules, _) = builtin_rules();
    for rule in &rules {
        let all = [
            Some(&rule.pattern),
            rule.unless.as_ref(),
            rule.unless_above.as_ref(),
        ];
        for re in all.into_iter().flatten() {
            if let Err(e) = re.compiled() {
                panic!("{}: {}: {e}", rule.name, re.as_str());
            }
            // Unicode \w and \b are the expensive classes; code identifiers are ASCII.
            let src = re.as_str().replace("(?-u:\\b)", "");
            assert!(
                !src.contains("\\b") && !src.contains("\\w") && !src.contains("\\d"),
                "{}: unicode class in {}",
                rule.name,
                re.as_str()
            );
        }
    }
}

#[test]
fn builtin_rules_share_compiled_programs() {
    let (a, _) = builtin_rules();
    let (b, _) = builtin_rules();
    assert!(
        a.iter()
            .zip(&b)
            .all(|(x, y)| x.pattern.same_program(&y.pattern))
    );
    let rule = &a[0];
    let _ = rule.pattern.compiled();
    assert!(
        b[0].pattern.is_compiled(),
        "a clone sees the shared program"
    );
}

#[test]
fn every_builtin_has_a_table_test_and_a_one_line_message() {
    let tests = [
        include_str!("builtin_rust_tests.rs"),
        include_str!("builtin_ts_tests.rs"),
        include_str!("builtin_python_tests.rs"),
        include_str!("builtin_java_tests.rs"),
        include_str!("builtin_go_tests.rs"),
    ]
    .concat();
    for rule in builtin_set().rules() {
        let name = &rule.name;
        assert!(
            tests.contains(&format!("\"{name}\"")),
            "{name} has no table test"
        );
        assert!(
            !rule.message.contains('\n') && rule.message.ends_with('.'),
            "{name}: message must be one line ending with '.'"
        );
        assert!(rule.message.len() <= 300, "{name}: message too long");
    }
}

#[test]
fn every_builtin_language_is_masked() {
    for rule in builtin_set().rules() {
        for lang in &rule.languages {
            assert!(
                crate::Syntax::for_ext(lang).is_some(),
                "{}: no masking for .{lang}",
                rule.name
            );
        }
    }
}

#[test]
fn severities_and_modes() {
    let set = builtin_set();
    let blocks: Vec<&str> = set
        .rules()
        .iter()
        .filter(|r| r.severity == Severity::Block)
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        blocks,
        [
            "go-no-empty-err-check",
            "java-no-empty-catch",
            "java-no-string-identity-compare",
            "py-no-bare-except",
            "py-no-breakpoint",
            "py-no-is-literal",
            "py-no-mutable-default",
            "py-no-swallowed-exception",
            "rust-no-dbg",
            "ts-no-debugger",
            "ts-no-empty-catch",
            "ts-no-explicit-any",
            "ts-no-ts-ignore",
        ]
    );
    let streams: Vec<&str> = set
        .rules()
        .iter()
        .filter(|r| r.mode == Mode::Stream)
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        streams,
        [
            "py-no-bare-except",
            "py-no-breakpoint",
            "rust-no-dbg",
            "ts-no-debugger",
            "ts-no-explicit-any",
        ]
    );
    // Multi-line rules see the following lines, which a streamed prefix may lack.
    assert!(
        set.rules()
            .iter()
            .all(|r| r.window == 1 || r.mode == Mode::AfterWrite)
    );
}
