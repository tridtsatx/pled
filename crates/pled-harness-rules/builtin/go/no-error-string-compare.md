---
name: go-no-error-string-compare
languages: [go]
match: '\.Error\(\)\s*[=!]=|[=!]=\s*[0-9A-Za-z_.]+\.Error\(\)|(?-u:\b)strings\.(?:Contains|HasPrefix|HasSuffix|EqualFold)\s*\(\s*[0-9A-Za-z_.]+\.Error\(\)'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_test.go', 'testdata/']
---
Compare errors with `errors.Is(err, ErrX)`/`errors.As(err, &target)` instead of matching the `err.Error()` text.
