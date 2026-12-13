---
name: java-no-empty-catch
languages: [java]
match: '(?-u:\b)catch\s*\([^)]*\)\s*\{\s*\}'
unless: '//|/\*|(?-u:\b)(?:ignored|expected|_)\s*\)'
window: 2
scope: code
severity: block
max_per_turn: 2
exclude: ['test/', '*Test.java', '*Tests.java', '*IT.java']
---
Handle the exception (rethrow it wrapped, return a fallback, or log it) instead of an empty `catch`; if ignoring it is correct, name the variable `ignored` and add a comment saying why.
