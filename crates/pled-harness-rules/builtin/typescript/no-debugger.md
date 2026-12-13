---
name: ts-no-debugger
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?-u:\b)debugger\s*(?:;|$)'
scope: code
severity: block
mode: stream
max_per_turn: 2
---
Delete the `debugger` statement and set a breakpoint in the debugger instead.
