---
name: ts-no-console-log
languages: [ts, tsx, mts, cts, js, jsx, mjs, cjs]
match: '(?-u:\b)console\.(?:log|debug|trace|dir)\s*\('
scope: code
severity: warn
max_per_turn: 2
exclude: ['*.test.ts', '*.spec.ts', '*.test.tsx', '*.spec.tsx', '*.test.js', '*.spec.js', '*.test.jsx', '*.spec.jsx', '__tests__/', 'scripts/', 'bin/', 'examples/']
---
Use the project's logger or delete the debugging output instead of leaving `console.log`/`console.debug` in the code.
