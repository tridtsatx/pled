---
name: ts-no-ts-ignore
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '@ts-(?:ignore|nocheck)(?-u:\b)'
scope: any
severity: block
max_per_turn: 2
---
Fix the type error; if a suppression is truly unavoidable, use `// @ts-expect-error <reason>` on that single line (it breaks once the error is gone) instead of `@ts-ignore`/`@ts-nocheck`.
