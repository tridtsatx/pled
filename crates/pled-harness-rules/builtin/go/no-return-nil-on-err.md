---
name: go-no-return-nil-on-err
languages: [go]
match: '(?m)(?-u:\b)if\s+(?:[^;{]+;\s*)?err\s*!=\s*nil\s*\{\s*return\s+nil(?:\s*,\s*nil)*\s*(?:\}|$)'
unless: '//|/\*'
window: 2
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_test.go', 'testdata/']
---
Return or wrap the error (`return fmt.Errorf("doing x: %w", err)`) instead of returning `nil` after `err != nil`; if dropping it is deliberate, say why in a comment.
