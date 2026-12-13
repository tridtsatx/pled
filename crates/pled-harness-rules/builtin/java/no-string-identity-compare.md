---
name: java-no-string-identity-compare
languages: [java]
match: '"\s*[=!]=|[=!]=\s*"[^"]*"\s*(?:[^.\s]|$)'
scope: code
severity: block
max_per_turn: 2
---
Compare strings with `.equals(...)` (`"lit".equals(s)` or `Objects.equals(a, b)`) instead of `==`/`!=`, which compare references.
