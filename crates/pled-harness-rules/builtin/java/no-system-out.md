---
name: java-no-system-out
languages: [java]
match: '(?-u:\b)System\.(?:out|err)\.(?:print|println|printf|format)\s*\('
scope: code
severity: warn
max_per_turn: 2
exclude: ['test/', '*Test.java', '*Tests.java', '*IT.java', 'Main.java', 'examples/']
---
Use the project's logger (e.g. SLF4J `log.info(...)`) instead of `System.out`/`System.err` in application code.
