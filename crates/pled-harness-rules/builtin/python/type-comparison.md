---
name: py-type-comparison
languages: [py]
match: '(?-u:\b)type\s*\([^()]*\)\s*[=!]=|[=!]=\s*type\s*\('
scope: code
severity: warn
max_per_turn: 2
---
Use `isinstance(x, T)` (or `type(x) is T` for an exact check) instead of comparing `type(x) == T`.
