---
name: java-no-print-stack-trace
languages: [java]
match: '\.printStackTrace\s*\(\s*\)'
scope: code
severity: warn
max_per_turn: 2
exclude: ['test/', '*Test.java', '*Tests.java', '*IT.java']
---
Log the exception with the project's logger (`log.error("context", e)`) or rethrow it instead of `printStackTrace()`.
