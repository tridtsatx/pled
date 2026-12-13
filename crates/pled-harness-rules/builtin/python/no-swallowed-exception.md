---
name: py-no-swallowed-exception
languages: [py]
match: '(?m)^[ \t]*except[ \t]*\(?[ \t]*(?:Exception|BaseException)[ \t]*\)?(?:[ \t]+as[ \t]+[0-9A-Za-z_]+)?[ \t]*:[ \t]*(?:\n[ \t]*)?(?:pass|\.\.\.)[ \t]*$'
unless: '#'
window: 2
scope: code
severity: block
max_per_turn: 2
---
Handle, log, or re-raise the exception instead of silently passing on `except Exception`; if ignoring it is correct, catch the specific exception (or use `contextlib.suppress(SpecificError)`) and say why in a comment.
