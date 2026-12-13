---
name: py-no-utcnow
languages: [py]
match: '(?-u:\b)datetime\.utc(?:now|fromtimestamp)\s*\('
scope: code
severity: warn
max_per_turn: 1
---
Use timezone-aware `datetime.now(timezone.utc)`/`datetime.fromtimestamp(ts, timezone.utc)` instead of the deprecated naive `utcnow()`/`utcfromtimestamp()`.
