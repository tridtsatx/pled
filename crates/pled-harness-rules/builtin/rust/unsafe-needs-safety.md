---
name: rust-unsafe-needs-safety
languages: [rs]
match: '(?-u:\b)unsafe\s*(?:\{|fn(?-u:\b)|impl(?-u:\b)|trait(?-u:\b)|extern(?-u:\b))'
unless_above: '//\s*SAFETY:|///?\s*#\s*Safety|//!\s*#\s*Safety'
unless: '//\s*SAFETY:'
scope: code
severity: warn
max_per_turn: 2
exclude: ['*_tests.rs', 'tests/']
---
Add a `// SAFETY:` comment directly above every `unsafe` block/fn/impl stating the invariant that makes it sound (or a `# Safety` doc section on an `unsafe fn`), or remove the `unsafe`.
