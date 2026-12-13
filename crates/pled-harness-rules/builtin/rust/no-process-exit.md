---
name: rust-no-process-exit
languages: [rs]
match: '(?-u:\b)process::exit\s*\('
scope: code
severity: warn
max_per_turn: 1
exclude: ['main.rs', 'bin/', 'build.rs', 'examples/', 'benches/', 'tests/', '*_tests.rs']
skip_test_code: true
---
Return an error to the caller instead of calling `process::exit` in library code, so destructors run and `main` decides the exit code.
