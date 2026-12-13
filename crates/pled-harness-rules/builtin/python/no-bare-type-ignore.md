---
name: py-no-bare-type-ignore
languages: [py, pyi]
match: '^\s*[^\s#].*#\s*type:\s*ignore(?:\s*$|\s*#|\s+[^\[\s])'
scope: any
severity: warn
max_per_turn: 2
---
Fix the type error, or scope the suppression to its rule (`# type: ignore[attr-defined]` for mypy, `# pyright: ignore[reportAttributeAccessIssue]` for pyright) instead of a bare `# type: ignore`.
