---
name: rust-no-silent-err-arm
languages: [rs]
match: '(?-u:\b)Err\s*\(\s*_[0-9A-Za-z_]*\s*\)\s*=>\s*(?:\{\s*\}|\(\s*\))'
unless: '//|/\*'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_tests.rs', 'tests/', 'benches/', 'examples/']
skip_test_code: true
---
Handle the error (propagate it with `?`, log it, or map it to a fallback) instead of discarding it with an empty `Err(_) => {}` arm; if ignoring it is correct, say why in a trailing `// comment`.
