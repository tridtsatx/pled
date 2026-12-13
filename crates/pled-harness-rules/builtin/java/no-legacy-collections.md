---
name: java-no-legacy-collections
languages: [java]
match: '(?-u:\b)new\s+(?:Vector|Hashtable|Stack|StringBuffer)\s*[<(]'
scope: code
severity: warn
max_per_turn: 1
---
Use `ArrayList`, `HashMap` (or `ConcurrentHashMap`), `ArrayDeque` or `StringBuilder` instead of the legacy synchronized `Vector`/`Hashtable`/`Stack`/`StringBuffer`.
