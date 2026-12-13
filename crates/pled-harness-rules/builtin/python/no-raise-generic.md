---
name: py-no-raise-generic
languages: [py]
match: '(?-u:\b)raise\s+(?:Exception|BaseException)\s*\('
scope: code
severity: warn
max_per_turn: 1
exclude: ['test_*', '*_test.py', 'tests/', 'test/', 'conftest.py']
---
Raise a specific exception (`ValueError`, `RuntimeError`, or a custom subclass) instead of a bare `Exception`, so callers can catch it precisely.
