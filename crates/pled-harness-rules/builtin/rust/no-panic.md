---
name: rust-no-panic
languages: [rs]
match: '(?-u:\b)panic!\s*[(\[{]'
unless: '(?i)//.*(?-u:\b)invariant:'
unless_above: '(?i)//.*(?-u:\b)invariant:'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_tests.rs', 'tests/', 'benches/', 'examples/', 'build.rs', 'test_support.rs']
skip_test_code: true
---
Return an error to the caller instead of `panic!` in non-test code; for a state that truly cannot happen use `unreachable!("why")`, or keep the panic with a `// INVARIANT: why` comment directly above.
