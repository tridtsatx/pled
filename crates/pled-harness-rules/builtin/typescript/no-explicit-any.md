---
name: ts-no-explicit-any
languages: [ts, tsx, mts, cts]
match: '(?::\s*any(?-u:\b)|(?-u:\b)as\s+any(?-u:\b)|[<,]\s*any\s*[>,\[]|(?-u:\b)any\s*\[\s*\]|\|\s*any(?-u:\b)|(?-u:\b)type\s+[0-9A-Za-z_]+\s*(?:<[^>]*>)?\s*=\s*any(?-u:\b)|<[0-9A-Za-z_\s,.]+=\s*any(?-u:\b)|(?-u:\b)(?:extends|keyof)\s+any(?-u:\b))'
scope: code
severity: block
mode: stream
max_per_turn: 3
exclude: ['*.d.ts']
---
Use `unknown` and narrow it, a concrete `type`/`interface` (with a type guard for untyped JSON), or a constrained generic (`<T extends ...>`) instead of `any`.
