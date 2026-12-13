---
name: rust-no-lossy-cast
languages: [rs]
match: '(?-u:\b)as\s+(?:u8|u16|u32|i8|i16|i32|f32)(?-u:\b)'
unless: '//'
scope: code
severity: warn
max_per_turn: 1
skip_test_code: true
exclude: ['*_tests.rs', 'tests/']
---
Use `T::from(x)` to widen or `T::try_from(x)` (handling the error) to narrow instead of `as`, which silently truncates or wraps; if truncation is intended, say so in a trailing `// comment`.
