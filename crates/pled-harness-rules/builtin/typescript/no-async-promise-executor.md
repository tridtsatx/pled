---
name: ts-no-async-promise-executor
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?-u:\b)new\s+Promise\s*(?:<[^>]*>\s*)?\(\s*async(?-u:\b)'
scope: code
severity: warn
max_per_turn: 1
---
Pass a synchronous executor to `new Promise` (or make the outer function `async` and `await` directly) instead of an `async` executor, whose thrown errors are lost.
