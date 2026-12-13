---
name: py-no-shell
languages: [py]
match: '(?-u:\b)os\.(?:system|popen)\s*\(|(?-u:\b)shell\s*=\s*True(?-u:\b)'
scope: code
severity: warn
max_per_turn: 1
exclude: ['test_*', '*_test.py', 'tests/', 'test/', 'conftest.py']
---
Run commands with `subprocess.run([...], check=True)` and an argument list instead of `os.system`/`os.popen`/`shell=True`, which go through the shell and invite injection.
