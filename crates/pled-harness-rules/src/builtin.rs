//! Built-in rule packs, embedded at compile time. To add a language: drop the
//! rule files under `builtin/<lang>/` and list them in [`PACKS`]. Users can also
//! add languages at runtime through `.pled/rules/*.md` without touching this.

use std::sync::LazyLock;

use crate::parse::parse_rule;
use crate::rule::{Origin, Rule, RuleError};

pub struct Pack {
    pub name: &'static str,
    /// `(file name, file content)`.
    pub files: &'static [(&'static str, &'static str)],
}

/// `(path, content)` pairs for files under `builtin/`.
macro_rules! rule_files {
    ($($file:literal),* $(,)?) => {
        &[$(($file, include_str!(concat!("../builtin/", $file)))),*]
    };
}

pub const PACKS: &[Pack] = &[
    Pack {
        name: "rust",
        files: rule_files![
            "rust/no-unwrap-expect.md",
            "rust/no-panic.md",
            "rust/no-silent-err-arm.md",
            "rust/no-process-exit.md",
            "rust/no-string-error.md",
            "rust/prefer-std-lazy.md",
            "rust/unsafe-needs-safety.md",
            "rust/no-todo.md",
            "rust/no-dbg.md",
            "rust/no-println.md",
            "rust/no-lossy-cast.md",
            "rust/no-box-leak.md",
            "rust/allow-needs-reason.md",
            "rust/no-transmute.md",
        ],
    },
    Pack {
        name: "typescript",
        files: rule_files![
            "typescript/no-explicit-any.md",
            "typescript/no-ts-ignore.md",
            "typescript/expect-error-needs-reason.md",
            "typescript/eslint-disable-needs-rule.md",
            "typescript/no-empty-catch.md",
            "typescript/no-debugger.md",
            "typescript/no-console-log.md",
            "typescript/no-var.md",
            "typescript/strict-equality.md",
            "typescript/prefer-union-over-enum.md",
            "typescript/no-non-null-assertion.md",
            "typescript/no-double-assertion.md",
            "typescript/no-async-promise-executor.md",
        ],
    },
    Pack {
        name: "python",
        files: rule_files![
            "python/no-bare-except.md",
            "python/no-swallowed-exception.md",
            "python/no-mutable-default.md",
            "python/no-breakpoint.md",
            "python/no-bare-type-ignore.md",
            "python/no-is-literal.md",
            "python/no-bare-noqa.md",
            "python/no-star-import.md",
            "python/no-eval.md",
            "python/no-shell.md",
            "python/none-comparison.md",
            "python/type-comparison.md",
            "python/no-utcnow.md",
            "python/prefer-builtin-generics.md",
            "python/open-with-context.md",
            "python/no-raise-generic.md",
        ],
    },
    Pack {
        name: "java",
        files: rule_files![
            "java/no-empty-catch.md",
            "java/no-string-identity-compare.md",
            "java/no-print-stack-trace.md",
            "java/no-system-out.md",
            "java/no-raw-collection.md",
            "java/no-legacy-collections.md",
            "java/prefer-java-time.md",
        ],
    },
    Pack {
        name: "go",
        files: rule_files![
            "go/no-empty-err-check.md",
            "go/no-return-nil-on-err.md",
            "go/wrap-with-w.md",
            "go/no-error-string-compare.md",
            "go/errors-new-sprintf.md",
            "go/no-exit-in-lib.md",
            "go/no-fmt-print.md",
            "go/no-ioutil.md",
            "go/prefer-any.md",
        ],
    },
];

type Parsed = (Vec<Rule>, Vec<RuleError>);

/// The embedded rules, parsed once per process. Their regexes compile on first use
/// and every clone shares that program, so any number of rule sets built from
/// these rules compile each pattern at most once.
static BUILTIN: LazyLock<Parsed> = LazyLock::new(|| {
    let mut rules = Vec::new();
    let mut errors = Vec::new();
    for pack in PACKS {
        for &(file, source) in pack.files {
            match parse_rule(source, Origin::Builtin(file)) {
                Ok(rule) => rules.push(rule),
                Err(e) => errors.push(e),
            }
        }
    }
    (rules, errors)
});

/// Every embedded rule. A malformed built-in is reported, not fatal (the unit tests
/// assert there are none).
pub fn builtin_rules() -> (Vec<Rule>, Vec<RuleError>) {
    BUILTIN.clone()
}
