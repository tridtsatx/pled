---
name: py-none-comparison
languages: [py]
match: '[=!]=\s*None(?-u:\b)|(?-u:\b)None\s*[=!]='
scope: code
severity: warn
max_per_turn: 2
---
Use `is None`/`is not None` instead of `== None`/`!= None` (for SQLAlchemy columns use `.is_(None)`/`.is_not(None)`).
