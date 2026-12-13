---
name: py-no-breakpoint
languages: [py]
match: '(?-u:\b)breakpoint\s*\(\s*\)|(?-u:\b)(?:i?pdb|pudb)\.set_trace\s*\(|^\s*from\s+(?:i?pdb|pudb)\s+import\s+set_trace(?-u:\b)'
scope: code
severity: block
mode: stream
max_per_turn: 2
---
Delete the leftover `breakpoint()`/`pdb.set_trace()` call and set a breakpoint in the debugger instead.
