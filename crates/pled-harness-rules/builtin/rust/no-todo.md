---
name: rust-no-todo
languages: [rs]
match: '(?-u:\b)(?:todo|unimplemented)!'
scope: code
severity: warn
max_per_turn: 2
skip_test_code: true
exclude: ['*_tests.rs', 'tests/']
---
Implement the behaviour now or return an error variant instead of leaving `todo!()`/`unimplemented!()`, which panic at runtime.
