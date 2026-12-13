---
name: ts-expect-error-needs-reason
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '@ts-expect-error\s*:?\s*(?:\*/\s*)?$'
scope: any
severity: warn
max_per_turn: 2
---
Write the reason after the directive (`// @ts-expect-error upstream types lack X`) so the next reader knows why the error is expected.
