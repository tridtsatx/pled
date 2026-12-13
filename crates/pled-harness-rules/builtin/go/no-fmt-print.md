---
name: go-no-fmt-print
languages: [go]
match: '(?-u:\b)fmt\.Print(?:ln|f)?\s*\('
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_test.go', 'testdata/', 'main.go', 'cmd/', 'examples/']
---
Use `log/slog` (or the project's logger), or write to an injected `io.Writer`, instead of `fmt.Print*` in library code.
