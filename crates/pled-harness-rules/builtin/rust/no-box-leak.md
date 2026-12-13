---
name: rust-no-box-leak
languages: [rs]
match: '(?-u:\b)Box::leak\s*\('
scope: code
severity: warn
max_per_turn: 1
skip_test_code: true
---
Use an owned value, an `Arc`, or a `OnceLock`/`LazyLock` static instead of `Box::leak`, which leaks the allocation for the rest of the process.
