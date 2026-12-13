---
name: py-no-star-import
languages: [py]
match: '^\s*from\s+[0-9A-Za-z_.]+\s+import\s+\*'
scope: code
severity: warn
max_per_turn: 1
exclude: ['__init__.py']
---
Import the names you use explicitly (`from pkg import a, b`) or the module itself (`import pkg`) instead of `import *`.
