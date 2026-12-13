//! Tables for the built-in `rust` pack.

use std::path::Path;

use crate::builtin_tests::{builtin_set, check_excluded, check_table, fires};
use crate::{ModeFilter, scan_added};

#[test]
fn rust_no_unwrap_expect() {
    check_table(
        "rust-no-unwrap-expect",
        "src/lib.rs",
        &[
            "let x = y.unwrap();",
            "let x = y.expect(\"msg\");",
            "a.b().unwrap()",
            "// INVARIANT: unrelated\n\nlet x = y.unwrap();",
        ],
        &[
            "let x = y.unwrap_or(1);",
            "let x = y.unwrap_or_else(|| 1);",
            "// y.unwrap()",
            "let s = \".unwrap()\";",
            "y.expect_err(\"x\");",
            "let x = y.unwrap(); // INVARIANT: set in new()",
            "// INVARIANT: the regex is a literal\nlet re = Regex::new(\"a\").expect(\"valid\");",
        ],
    );
    check_excluded(
        "rust-no-unwrap-expect",
        "let x = y.unwrap();",
        &[
            "src/foo_tests.rs",
            "tests/it.rs",
            "crates/x/benches/b.rs",
            "build.rs",
        ],
    );
}

#[test]
fn rust_test_code_is_skipped() {
    let code = "#[cfg(test)]\nmod tests {\n    fn t() { Some(1).unwrap(); }\n}\nfn later() { Some(1).unwrap(); }\n";
    let report = scan_added(
        builtin_set(),
        Path::new("src/lib.rs"),
        None,
        code,
        ModeFilter::AfterWrite,
    );
    let lines: Vec<usize> = report.findings.iter().map(|f| f.line).collect();
    assert_eq!(lines, vec![5]);

    assert!(!fires(
        "rust-no-unwrap-expect",
        "src/lib.rs",
        "#[test]\nfn t() {\n    x.unwrap();\n}\n"
    ));
    assert!(!fires(
        "rust-no-unwrap-expect",
        "src/lib.rs",
        "#[cfg(test)]\nmod tests;\n"
    ));
    assert!(fires(
        "rust-no-unwrap-expect",
        "src/lib.rs",
        "#[cfg(test)]\nmod tests;\nfn a() { x.unwrap(); }\n"
    ));
}

#[test]
fn rust_no_panic() {
    check_table(
        "rust-no-panic",
        "src/lib.rs",
        &[
            "panic!(\"bad state\");",
            "    _ => panic!(\"unexpected {x}\"),",
            "std::panic!(\"x\")",
        ],
        &[
            "// panic!(\"x\")",
            "let s = \"panic!(\";",
            "unreachable!(\"checked above\")",
            "std::panic::catch_unwind(f)",
            "fn panic_handler() {}",
            "// INVARIANT: len checked by the caller\npanic!(\"empty\");",
            "#[test]\nfn t() {\n    panic!(\"x\");\n}\n",
        ],
    );
    check_excluded(
        "rust-no-panic",
        "panic!(\"x\");",
        &["tests/it.rs", "src/a_tests.rs", "build.rs", "examples/e.rs"],
    );
}

#[test]
fn rust_no_silent_err_arm() {
    check_table(
        "rust-no-silent-err-arm",
        "src/lib.rs",
        &[
            "    Err(_) => {}",
            "Err(_e) => (),",
            "match f() { Ok(v) => use_it(v), Err(_) => {} }",
        ],
        &[
            "Err(e) => return Err(e.into()),",
            "Err(_) => continue,",
            "Err(_) => {} // receiver gone: nothing to notify",
            "Err(_) => { /* already closed */ }",
            "Err(_) => default(),",
            "// Err(_) => {}",
        ],
    );
}

#[test]
fn rust_no_process_exit() {
    check_table(
        "rust-no-process-exit",
        "src/config.rs",
        &["std::process::exit(1);", "process::exit(code)"],
        &[
            "// process::exit(1)",
            "let s = \"process::exit(\";",
            "return Err(Error::Fatal);",
            "fn exit() {}",
        ],
    );
    check_excluded(
        "rust-no-process-exit",
        "std::process::exit(1);",
        &["src/main.rs", "src/bin/tool.rs", "build.rs"],
    );
}

#[test]
fn rust_no_string_error() {
    check_table(
        "rust-no-string-error",
        "src/lib.rs",
        &[
            "pub fn parse(s: &str) -> Result<u32, String> {",
            "pub(crate) async fn load() -> Result<Vec<u8>, String> {",
            "pub fn f() -> Result<HashMap<String, String>, String> {",
            "pub fn g() -> Result<(), &'static str> {",
            "    pub fn h(&self) -> Result<(), String>;",
        ],
        &[
            "fn private() -> Result<u32, String> {",
            "pub fn f() -> Result<HashMap<String, String>, Error> {",
            "pub fn f() -> Result<(String, String), Error> {",
            "pub fn name(&self) -> String {",
            "pub fn f() -> Result<String, Error> {",
            "// pub fn f() -> Result<(), String> {",
        ],
    );
    check_excluded(
        "rust-no-string-error",
        "pub fn f() -> Result<(), String> {",
        &["src/main.rs", "src/bin/x.rs", "tests/it.rs"],
    );
}

#[test]
fn rust_prefer_std_lazy() {
    check_table(
        "rust-prefer-std-lazy",
        "src/lib.rs",
        &[
            "lazy_static! {",
            "use once_cell::sync::Lazy;",
            "use once_cell::sync::{Lazy, OnceCell};",
            "static RE: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(f);",
        ],
        &[
            "use std::sync::LazyLock;",
            "static X: OnceLock<u8> = OnceLock::new();",
            "// lazy_static! {",
            "let s = \"once_cell::sync::Lazy\";",
        ],
    );
}

#[test]
fn rust_unsafe_needs_safety() {
    check_table(
        "rust-unsafe-needs-safety",
        "src/lib.rs",
        &[
            "let p = unsafe { *ptr };",
            "pub unsafe fn f() {}",
            "unsafe impl Send for X {}",
            "// SAFETY: fine\n\nunsafe { go() }",
            "// SAFETY: fine\nlet a = 1;\nunsafe { go() }",
        ],
        &[
            "// SAFETY: ptr is valid\nlet p = unsafe { *ptr };",
            "// SAFETY: a\n// continued\nunsafe { go() }",
            "// SAFETY: a\n#[inline]\nunsafe fn f() {}",
            "unsafe { go() } // SAFETY: ok",
            "/// # Safety\n/// caller upholds x\npub unsafe fn f() {}",
            "#![forbid(unsafe_code)]",
            "// unsafe { }",
            "let s = \"unsafe {\";",
            "let unsafe_count = 1;",
        ],
    );
}

#[test]
fn rust_no_todo() {
    check_table(
        "rust-no-todo",
        "src/lib.rs",
        &["todo!()", "unimplemented!(\"x\")", "    todo!"],
        &[
            "// todo!()",
            "let s = \"todo!()\";",
            "fn todo() {}",
            "mytodo!()",
        ],
    );
}

#[test]
fn rust_no_dbg() {
    check_table(
        "rust-no-dbg",
        "src/lib.rs",
        &["dbg!(x);", "let y = dbg!(x + 1);"],
        &["// dbg!(x)", "fn dbg() {}", "xdbg!(x);"],
    );
}

#[test]
fn rust_no_println() {
    check_table(
        "rust-no-println",
        "src/lib.rs",
        &["println!(\"hi\");", "eprintln!(\"{e}\");", "print!(\"x\");"],
        &[
            "// println!(\"x\")",
            "let s = \"println!(\";",
            "writeln!(out, \"x\")?;",
            "format!(\"x\")",
            "#[cfg(test)]\nmod t {\n fn a() { println!(\"x\"); }\n}\n",
        ],
    );
    check_excluded(
        "rust-no-println",
        "println!(\"hi\");",
        &[
            "src/main.rs",
            "src/bin/tool.rs",
            "build.rs",
            "examples/a.rs",
        ],
    );
}

#[test]
fn rust_no_lossy_cast() {
    check_table(
        "rust-no-lossy-cast",
        "src/lib.rs",
        &[
            "let a = x as u8;",
            "let a = x as i32;",
            "let a = n as f32;",
            "let a = n as u16;",
        ],
        &[
            "let a = x as u64;",
            "let a = x as usize;",
            "let a = x as f64;",
            "let a = x as i64;",
            "let a = x as u128;",
            "use foo as u8x;",
            "// x as u8",
            "let lo = x as u8; // truncation intended: low byte",
        ],
    );
}

#[test]
fn rust_no_box_leak() {
    check_table(
        "rust-no-box-leak",
        "src/lib.rs",
        &[
            "Box::leak(b)",
            "let s: &'static str = Box::leak(s.into_boxed_str());",
        ],
        &["// Box::leak(x)", "Box::new(x)", "let s = \"Box::leak(\";"],
    );
}

#[test]
fn rust_allow_needs_reason() {
    check_table(
        "rust-allow-needs-reason",
        "src/lib.rs",
        &[
            "#[allow(clippy::too_many_arguments)]",
            "#![allow(clippy::module_inception)]",
            "#[allow(clippy::a, clippy::b)]",
            "#[allow(dead_code)]",
            "#[allow(unused_imports, unused_variables)]",
            "#[expect(clippy::cast_possible_truncation)]",
        ],
        &[
            "#[allow(clippy::too_many_arguments, reason = \"builder\")]",
            "#[expect(dead_code, reason = \"used by the macro\")]",
            "#[allow(clippy::x)] // why: generated code",
            "#[allow(non_snake_case)]",
            "#[warn(clippy::x)]",
            "// #[allow(clippy::x)]",
        ],
    );
}

#[test]
fn rust_no_transmute() {
    check_table(
        "rust-no-transmute",
        "src/lib.rs",
        &[
            "let x: u32 = std::mem::transmute(y);",
            "mem::transmute::<u32, f32>(y)",
            "transmute(y)",
        ],
        &[
            "// transmute(x)",
            "transmute_copy(&x)",
            "fn transmute_ok() {}",
            "let s = \"transmute(\";",
            "// SAFETY: same layout, repr(C)\nlet b: B = unsafe { std::mem::transmute(a) };",
        ],
    );
}
