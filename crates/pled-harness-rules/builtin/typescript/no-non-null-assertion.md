---
name: ts-no-non-null-assertion
languages: [ts, tsx, mts, cts]
match: '[0-9A-Za-z_)\]]!(?:\.[A-Za-z_$]|\[)'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*.d.ts', '*.test.ts', '*.spec.ts', '*.test.tsx', '*.spec.tsx', '__tests__/']
---
Narrow the value instead of asserting it non-null with `!`: check it first (`if (!x) throw ...` / early return) or use `?.` / `??` with a fallback.
