---
name: rust-no-transmute
languages: [rs]
match: '(?-u:\b)transmute\s*(?:::\s*<[^>]*>\s*)?\('
unless: '//\s*SAFETY:'
unless_above: '//\s*SAFETY:'
scope: code
severity: warn
max_per_turn: 1
exclude: ['*_tests.rs', 'tests/']
---
Use a safe conversion (`from_ne_bytes`, `to_bits`, `TryFrom`, a `#[repr]` enum with `TryFrom<u8>`, or a pointer cast) instead of `std::mem::transmute`; if it is unavoidable, add a `// SAFETY:` comment directly above stating layout and validity.
