---
name: go-errors-new-sprintf
languages: [go]
match: '(?-u:\b)errors\.New\s*\(\s*fmt\.Sprintf\s*\('
scope: code
severity: warn
max_per_turn: 1
---
Use `fmt.Errorf(...)` instead of `errors.New(fmt.Sprintf(...))`.
