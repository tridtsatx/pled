---
name: py-no-eval
languages: [py]
match: '(?:^\s*|[=(,\[{:+]\s*|(?-u:\b)(?:return|await|yield|if|elif|and|or|not)\s+)(?:eval|exec)\s*\('
scope: code
severity: warn
max_per_turn: 1
exclude: ['test_*', '*_test.py', 'tests/', 'test/', 'conftest.py']
---
Parse the input explicitly (`ast.literal_eval`, `json.loads`, a dispatch dict) instead of `eval`/`exec`, which execute arbitrary code.
