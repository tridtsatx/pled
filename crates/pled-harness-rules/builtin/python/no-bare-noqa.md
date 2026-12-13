---
name: py-no-bare-noqa
languages: [py, pyi]
match: '(?i)#\s*noqa(?:\s*$|\s*#|\s+[^:\s])'
scope: any
severity: warn
max_per_turn: 2
---
List the exact codes (`# noqa: E501`) instead of a bare `# noqa`, which silences every check on the line.
