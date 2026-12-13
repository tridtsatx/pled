---
name: go-no-empty-err-check
languages: [go]
match: '(?-u:\b)if\s+(?:[^;{]+;\s*)?err\s*!=\s*nil\s*\{\s*\}'
unless: '//|/\*'
window: 2
scope: code
severity: block
max_per_turn: 2
---
Handle the error, returning it wrapped (`return fmt.Errorf("doing x: %w", err)`) or logging it, instead of an empty `if err != nil {}` block.
