use pretty_assertions::assert_eq;

use crate::{Syntax, mask_code, rust_test_lines};

fn sp(n: usize) -> String {
    " ".repeat(n)
}

fn rs(s: &str) -> String {
    mask_code(s, Syntax::Rust)
}

#[test]
fn mask_preserves_length_and_newlines() {
    let src = "let s = \"héllo\"; // ünï\n/* a\nb */ let c = 'é';\n";
    for syn in [
        Syntax::Rust,
        Syntax::CLike,
        Syntax::Go,
        Syntax::Python,
        Syntax::Hash,
    ] {
        let out = mask_code(src, syn);
        assert_eq!(out.len(), src.len());
        assert_eq!(out.matches('\n').count(), src.matches('\n').count());
    }
}

#[test]
fn rust_strings_comments_chars() {
    assert_eq!(
        rs("a(\"x.unwrap()\"); // y.unwrap()"),
        format!("a(\"{}\"); {}", sp(10), sp(13))
    );
    assert_eq!(rs("let c = 'x';"), "let c = ' ';");
    assert_eq!(rs("let c = '\\n';"), "let c = '  ';");
    assert_eq!(rs("fn f<'a>(x: &'a str) {}"), "fn f<'a>(x: &'a str) {}");
    assert_eq!(rs("/* a /* b */ c */ x"), format!("{}x", sp(18)));
    assert_eq!(rs("let s = r#\"a\"b\"#; z"), "let s = r#\"   \"#; z");
    assert_eq!(rs("let s = \"a\\\"b\"; z"), "let s = \"    \"; z");
}

#[test]
fn clike_template_and_quotes() {
    let m = mask_code("x(`a\nb`); y('z') // c", Syntax::CLike);
    assert_eq!(m, format!("x(` \n `); y(' ') {}", sp(4)));
    // unterminated quote ends at the newline
    let m = mask_code("don't\nx", Syntax::CLike);
    assert_eq!(m, "don' \nx");
}

#[test]
fn hash_syntax() {
    assert_eq!(
        mask_code("a = \"x\" # c\nb", Syntax::Hash),
        format!("a = \" \" {}\nb", sp(3))
    );
    assert_eq!(
        mask_code("\"\"\"abc\ndef\"\"\" z", Syntax::Hash),
        "\"\"\"   \n   \"\"\" z"
    );
}

fn py(s: &str) -> String {
    mask_code(s, Syntax::Python)
}

#[test]
fn python_comments_and_strings() {
    assert_eq!(py("x = 'a' # c"), format!("x = ' ' {}", sp(3)));
    assert_eq!(py("s = \"\"\"a\nb\"\"\" z"), "s = \"\"\" \n \"\"\" z");
    assert_eq!(py("s = '''a\"b''' z"), "s = '''   ''' z");
    // Prefixes stay code, contents are blanked; `\"` does not close a raw string.
    assert_eq!(py("r'\\d+' rb\"x\""), "r'   ' rb\" \"");
    assert_eq!(py("r\"a\\\"b\" z"), "r\"    \" z");
    // An unterminated single-quoted string stops at the newline.
    assert_eq!(py("x = 'abc\ny = 1"), "x = '   \ny = 1");
}

#[test]
fn python_fstrings() {
    // Quotes inside replacement fields open nested strings (PEP 701).
    assert_eq!(
        py("f\"{d[\"k\"]}\" + eval(x)"),
        format!("f\"{}\" + eval(x)", sp(8))
    );
    assert_eq!(py("f'{x!r:>{w}}' z"), format!("f'{}' z", sp(10)));
    // `{{` is a literal brace, not a field.
    assert_eq!(py("f'{{' z"), "f'  ' z");
    // `elf'` is not an f-string prefix.
    assert_eq!(py("elf'{' z'"), "elf' ' z'");
    assert_eq!(py("t'{a}' z"), format!("t'{}' z", sp(3)));
}

#[test]
fn go_raw_strings() {
    let go = |s: &str| mask_code(s, Syntax::Go);
    assert_eq!(go("a := `\\` + b // c"), format!("a := ` ` + b {}", sp(4)));
    assert_eq!(go("t := `x\ny` z"), "t := ` \n ` z");
    assert_eq!(go("r := '\\'' z"), "r := '  ' z");
}

#[test]
fn clike_text_blocks() {
    let java = "String s = \"\"\"\n  a \\\"\"\" b\n  \"\"\"; x();";
    assert_eq!(
        mask_code(java, Syntax::CLike),
        format!("String s = \"\"\"\n{}\n  \"\"\"; x();", sp(10))
    );
}

#[test]
fn syntax_for_new_languages() {
    assert_eq!(Syntax::for_ext("py"), Some(Syntax::Python));
    assert_eq!(Syntax::for_ext("pyi"), Some(Syntax::Python));
    assert_eq!(Syntax::for_ext("go"), Some(Syntax::Go));
    assert_eq!(Syntax::for_ext("java"), Some(Syntax::CLike));
    assert_eq!(Syntax::for_ext("sh"), Some(Syntax::Hash));
}

#[test]
fn test_regions() {
    let src = "fn a() {}\n#[cfg(test)]\nmod t {\n    fn x() {\n    }\n}\nfn b() {}\n";
    let flags = rust_test_lines(&rs(src));
    assert_eq!(flags, vec![false, true, true, true, true, true, false]);

    let one_line = "#[test] fn t() { x(); }\nfn b() {}\n";
    assert_eq!(rust_test_lines(&rs(one_line)), vec![true, false]);

    let braces_in_string = "#[cfg(test)]\nmod t {\n  const S: &str = \"}\";\n}\nfn z() {}\n";
    assert_eq!(
        rust_test_lines(&rs(braces_in_string)),
        vec![true, true, true, true, false]
    );
}
