---
name: py-prefer-builtin-generics
languages: [py, pyi]
match: '^\s*from\s+typing\s+import(?-u:\b).*(?-u:\b)(?:List|Dict|Set|FrozenSet|Tuple|Type|DefaultDict|Deque)(?-u:\b)|(?-u:\b)typing\.(?:List|Dict|Set|FrozenSet|Tuple|Type|DefaultDict|Deque)(?-u:\b)'
scope: code
severity: warn
max_per_turn: 1
---
Use the built-in generics (`list[int]`, `dict[str, int]`, `tuple[int, ...]`, `type[C]`, `collections.deque[T]`) instead of the deprecated `typing.List`/`Dict`/`Tuple`/... aliases.
