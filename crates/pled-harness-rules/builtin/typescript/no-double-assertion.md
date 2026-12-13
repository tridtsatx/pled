---
name: ts-no-double-assertion
languages: [ts, tsx, mts, cts]
match: '(?-u:\b)as\s+unknown\s+as(?-u:\b)'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*.test.ts', '*.spec.ts', '*.test.tsx', '*.spec.tsx', '__tests__/']
---
Fix the types with a type guard, a generic, or a correct annotation instead of forcing them with `as unknown as T`.
