---
name: rust-prefer-std-lazy
languages: [rs]
match: '(?-u:\b)lazy_static!|(?-u:\b)once_cell::(?:sync|unsync)::(?:Lazy|OnceCell|\{)'
scope: code
severity: warn
max_per_turn: 1
---
Use `std::sync::LazyLock`/`OnceLock` (or `std::cell::LazyCell`/`OnceCell`), stable since Rust 1.80, instead of `lazy_static!` or the `once_cell` crate.
