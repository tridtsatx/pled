---
name: rust-no-println
languages: [rs]
match: '(?-u:\b)(?:println|eprintln|print|eprint)!\s*\('
scope: code
severity: warn
max_per_turn: 2
skip_test_code: true
exclude: ['main.rs', 'bin/', 'build.rs', 'examples/', 'benches/', 'tests/', '*_tests.rs']
---
Use `log::info!`/`warn!`/`debug!` or return the text to the caller instead of printing to stdout/stderr from library code.
