---
name: go-wrap-with-w
languages: [go]
match: '(?-u:\b)fmt\.Errorf\s*\(\s*"[^"]*"\s*,[^)]*(?-u:\b)err(?-u:\b)'
unless: '^fmt\.Errorf\s*\(\s*"(?:[^"%\\]|\\.|%%|%[^vs%])*"|%w'
scope: code
severity: warn
max_per_turn: 2
---
Wrap the error with `%w` (`fmt.Errorf("doing x: %w", err)`) so callers can use `errors.Is`/`errors.As`, instead of flattening it with `%v`/`%s`.
