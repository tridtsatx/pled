---
name: py-open-with-context
languages: [py]
match: '^\s*[0-9A-Za-z_]+\s*=\s*open\s*\('
scope: code
severity: warn
max_per_turn: 1
exclude: ['test_*', '*_test.py', 'tests/', 'test/', 'conftest.py']
---
Open the file in a `with open(...) as f:` block so it is closed on every path, instead of assigning `open(...)` to a variable.
