---
name: go-prefer-any
languages: [go]
match: '(?-u:\b)interface\s*\{\s*\}'
scope: code
severity: warn
max_per_turn: 1
---
Write `any` instead of `interface{}` (Go 1.18+).
