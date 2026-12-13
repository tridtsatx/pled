---
name: py-no-mutable-default
languages: [py]
match: '(?-u:\b)def\s+[0-9A-Za-z_]+\s*(?:\[[^\]]*\]\s*)?\((?:[^()]|\([^()]*\))*?=\s*(?:\[\s*\]|\{\s*\}|(?:list|dict|set)\(\s*\))\s*[,)]|^\s*\*{0,2}[0-9A-Za-z_]+\s*:[^=]+=\s*(?:\[\s*\]|\{\s*\}|(?:list|dict|set)\(\s*\))\s*[,)]'
scope: code
severity: block
max_per_turn: 2
---
Default the parameter to `None` and create the list/dict/set inside the function (`if items is None: items = []`), because a mutable default is shared by every call.
