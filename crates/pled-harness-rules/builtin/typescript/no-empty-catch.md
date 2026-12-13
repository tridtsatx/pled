---
name: ts-no-empty-catch
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?-u:\b)catch\s*(?:\([^)]*\))?\s*\{\s*\}|\.catch\s*\(\s*(?:\([^)]*\)|[0-9A-Za-z_]+)\s*=>\s*\{\s*\}\s*\)'
unless: '//|/\*'
window: 2
scope: code
severity: block
max_per_turn: 2
---
Handle the error (rethrow it, return a fallback, or log it) instead of an empty `catch`; if ignoring it is really correct, put a comment inside the block saying why.
