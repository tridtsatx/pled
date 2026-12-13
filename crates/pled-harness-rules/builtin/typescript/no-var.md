---
name: ts-no-var
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?:^\s*(?:export\s+)?|[;({]\s*)var\s+[A-Za-z_$\[{]'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*.d.ts']
---
Use `const` (or `let` when the binding is reassigned) instead of the function-scoped, hoisted `var`.
