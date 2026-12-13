---
name: rust-no-dbg
languages: [rs]
match: '(?-u:\b)dbg!\s*\('
scope: code
severity: block
mode: stream
max_per_turn: 2
---
Delete the leftover `dbg!(...)` debug print; use `log::debug!` if the value is worth keeping.
