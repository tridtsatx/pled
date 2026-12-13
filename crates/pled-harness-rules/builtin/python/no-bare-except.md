---
name: py-no-bare-except
languages: [py]
match: '^\s*except\s*:'
scope: code
severity: block
mode: stream
max_per_turn: 2
---
Catch the exceptions you expect (`except (ValueError, KeyError):`), or `except Exception:` at a boundary that logs or re-raises, instead of a bare `except:`, which also traps `KeyboardInterrupt` and `SystemExit`.
