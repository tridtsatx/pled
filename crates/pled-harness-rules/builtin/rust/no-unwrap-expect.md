---
name: rust-no-unwrap-expect
languages: [rs]
match: '\.(?:unwrap|expect)\('
unless: '(?i)//.*(?-u:\b)invariant:'
unless_above: '(?i)//.*(?-u:\b)invariant:'
scope: code
severity: warn
max_per_turn: 3
exclude: ['*_tests.rs', 'tests/', 'benches/', 'examples/', 'build.rs', 'test_support.rs']
skip_test_code: true
---
Propagate the failure with `?` (add a `thiserror` variant if needed) or handle `None`/`Err` explicitly instead of `.unwrap()`/`.expect()`; if it provably cannot fail, keep it with a `// INVARIANT: why` comment on that line or directly above.
