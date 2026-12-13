---
name: go-no-exit-in-lib
languages: [go]
match: '(?-u:\b)log\.Fatal(?:f|ln)?\s*\(|(?-u:\b)os\.Exit\s*\('
scope: code
severity: warn
max_per_turn: 1
exclude: ['*_test.go', 'testdata/', 'main.go', 'cmd/', 'examples/']
---
Return the error to the caller instead of `log.Fatal*`/`os.Exit` in library code; only `main` decides when the process exits, and deferred calls do not run on exit.
