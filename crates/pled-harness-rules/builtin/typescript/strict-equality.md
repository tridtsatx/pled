---
name: ts-strict-equality
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?:^|[^=!<>])==(?:[^=]|$)|!=(?:[^=]|$)'
unless: '^.?\s*(?:==|!=)\s*null(?-u:\b)'
scope: code
severity: warn
max_per_turn: 2
---
Use `===`/`!==` instead of `==`/`!=`, which coerce types; the only accepted loose comparison is `== null`/`!= null` for a null-or-undefined check.
