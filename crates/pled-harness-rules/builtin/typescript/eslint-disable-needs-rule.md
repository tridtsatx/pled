---
name: ts-eslint-disable-needs-rule
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?-u:\b)eslint-disable(?:-next-line|-line)?\s*(?:\*/\s*)?$'
scope: any
severity: warn
max_per_turn: 2
---
Name the exact rule and the reason (`// eslint-disable-next-line rule-name -- why`) instead of a blanket `eslint-disable`, which silences every rule.
