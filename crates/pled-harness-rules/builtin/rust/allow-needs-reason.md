---
name: rust-allow-needs-reason
languages: [rs]
match: '#!?\[(?:allow|expect)\(\s*(?:clippy::[A-Za-z0-9_:]+|dead_code|unused[a-z_]*)(?:\s*,\s*(?:clippy::[A-Za-z0-9_:]+|dead_code|unused[a-z_]*))*\s*,?\s*\)\]'
unless: '\)\]\s*//\s*\S'
scope: code
severity: warn
max_per_turn: 2
---
Fix the lint instead of silencing it, or state why with `#[expect(lint, reason = "why")]`, which also warns once the suppression is no longer needed.
