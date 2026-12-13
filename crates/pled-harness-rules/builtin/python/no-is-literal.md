---
name: py-no-is-literal
languages: [py]
match: '(?-u:\b)is\s+(?:not\s+)?(?:[rbfuRBFU]{0,2}["']|-?[0-9])'
scope: code
severity: block
max_per_turn: 2
---
Compare values with `==`/`!=` instead of `is` against a literal (`is` tests identity and raises a SyntaxWarning); keep `is` for `None`, `True`, `False` and sentinels.
