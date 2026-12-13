---
name: rust-no-string-error
languages: [rs]
match: '(?-u:\b)pub(?:\([^)]*\))?\s+(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn(?-u:\b).*->\s*(?:std::result::)?Result<.*,\s*(?:String|&(?:'static\s+)?str)\s*>\s*(?:[{;]|where(?-u:\b)|$)'
scope: code
severity: warn
max_per_turn: 1
exclude: ['main.rs', 'bin/', 'build.rs', 'examples/', 'tests/', '*_tests.rs']
skip_test_code: true
---
Return a typed error (a `thiserror` enum, or `anyhow::Result` in a binary) instead of `Result<_, String>` from a public function, so callers can match on the failure.
