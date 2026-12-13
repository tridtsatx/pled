use crate::syntax::{Lang, Lexer, TokenKind};

type Parts<'a> = Vec<(Option<TokenKind>, &'a str)>;

fn lex<'a>(lx: &mut Lexer, line: &'a str) -> Parts<'a> {
    lx.lex_line(line)
        .iter()
        .map(|t| (t.kind, &line[t.range.clone()]))
        .collect()
}

fn parts(lang: Lang, line: &str) -> Parts<'_> {
    lex(&mut Lexer::for_lang(lang), line)
}

fn has(p: &Parts, kind: TokenKind, text: &str) -> bool {
    p.iter().any(|(k, s)| *k == Some(kind) && *s == text)
}

#[test]
fn tokens_tile_every_line() {
    for lang in [Lang::Java, Lang::Cpp, Lang::CSharp, Lang::Go, Lang::Php] {
        let line = "  @A x = f(\"s\", 'c', 1.5e-3); // end \u{44f}";
        let total: usize = Lexer::for_lang(lang)
            .lex_line(line)
            .iter()
            .map(|t| t.range.len())
            .sum();
        assert_eq!(total, line.len());
    }
}

#[test]
fn java_sample() {
    let p = parts(
        Lang::Java,
        "@Override public static int run(String s) { return 0x1F; } // done",
    );
    assert!(has(&p, TokenKind::Function, "@Override"));
    assert!(has(&p, TokenKind::Keyword, "public"));
    assert!(has(&p, TokenKind::Keyword, "static"));
    assert!(has(&p, TokenKind::Type, "int"));
    assert!(has(&p, TokenKind::Type, "String"));
    assert!(has(&p, TokenKind::Function, "run"));
    assert!(has(&p, TokenKind::Number, "0x1F"));
    assert!(has(&p, TokenKind::Comment, "// done"));
    let p = parts(Lang::Java, "@interface Foo {} char c = '\\n'; @a.b.C");
    assert!(has(&p, TokenKind::Keyword, "@interface"));
    assert!(has(&p, TokenKind::String, "'\\n'"));
    assert!(has(&p, TokenKind::Function, "@a.b.C"));
}

#[test]
fn java_text_block_spans_lines() {
    let mut lx = Lexer::for_lang(Lang::Java);
    let a = lex(&mut lx, "String s = \"\"\"");
    assert!(has(&a, TokenKind::String, "\"\"\""));
    assert!(lx.in_block());
    let b = lex(&mut lx, "  inside \"quoted\" int");
    assert_eq!(
        b,
        vec![(Some(TokenKind::String), "  inside \"quoted\" int")]
    );
    let c = lex(&mut lx, "\"\"\"; int x;");
    assert!(has(&c, TokenKind::String, "\"\"\""));
    assert!(has(&c, TokenKind::Type, "int"));
    assert!(!lx.in_block());
}

#[test]
fn block_comment_spans_lines() {
    let mut lx = Lexer::for_lang(Lang::Cpp);
    let a = lex(&mut lx, "int x; /* start");
    assert!(has(&a, TokenKind::Comment, "/* start"));
    assert!(lx.in_block());
    let b = lex(&mut lx, "   if while");
    assert_eq!(b, vec![(Some(TokenKind::Comment), "   if while")]);
    let c = lex(&mut lx, "end */ return 1;");
    assert!(has(&c, TokenKind::Comment, "end */"));
    assert!(has(&c, TokenKind::Keyword, "return"));
    assert!(!lx.in_block());
}

#[test]
fn kotlin_sample() {
    let p = parts(
        Lang::Kotlin,
        "@Composable fun greet(name: String): Int = 42 // hi",
    );
    assert!(has(&p, TokenKind::Function, "@Composable"));
    assert!(has(&p, TokenKind::Keyword, "fun"));
    assert!(has(&p, TokenKind::Function, "greet"));
    assert!(has(&p, TokenKind::Type, "String"));
    assert!(has(&p, TokenKind::Type, "Int"));
    assert!(has(&p, TokenKind::Number, "42"));
    let mut lx = Lexer::for_lang(Lang::Kotlin);
    lex(&mut lx, "val s = \"\"\"raw");
    assert!(lx.in_block());
    let b = lex(&mut lx, "text\"\"\".trim()");
    assert!(has(&b, TokenKind::String, "text\"\"\""));
    assert!(has(&b, TokenKind::Function, "trim"));
}

#[test]
fn c_preprocessor_and_header() {
    let p = parts(Lang::C, "#include <stdio.h>");
    assert!(has(&p, TokenKind::Keyword, "#include"));
    assert!(has(&p, TokenKind::String, "<stdio.h>"));
    let p = parts(Lang::C, "#include \"local.h\"");
    assert!(has(&p, TokenKind::String, "\"local.h\""));
    let p = parts(Lang::C, "  #  define MAX 10");
    assert!(has(&p, TokenKind::Keyword, "#  define"));
    assert!(has(&p, TokenKind::Number, "10"));
    // `#` mid-line is an operator, not a directive.
    let p = parts(Lang::C, "x = a # b");
    assert!(has(&p, TokenKind::Operator, "#"));
}

#[test]
fn c_sample() {
    let p = parts(
        Lang::C,
        "static const size_t N = 3; int main(void) { return NULL; }",
    );
    assert!(has(&p, TokenKind::Keyword, "static"));
    assert!(has(&p, TokenKind::Type, "size_t"));
    assert!(has(&p, TokenKind::Type, "int"));
    assert!(has(&p, TokenKind::Function, "main"));
    assert!(has(&p, TokenKind::Keyword, "NULL"));
    // ALL_CAPS macros are not types in C.
    assert!(!has(&p, TokenKind::Type, "N"));
}

#[test]
fn cpp_sample_and_raw_string() {
    let p = parts(
        Lang::Cpp,
        "template <typename T> constexpr std::vector<T> v{1, 2}; // c++",
    );
    assert!(has(&p, TokenKind::Keyword, "template"));
    assert!(has(&p, TokenKind::Keyword, "typename"));
    assert!(has(&p, TokenKind::Keyword, "constexpr"));
    assert!(has(&p, TokenKind::Type, "vector"));
    assert!(has(&p, TokenKind::Number, "2"));
    assert!(has(&p, TokenKind::Comment, "// c++"));
    let p = parts(Lang::Cpp, "auto s = R\"(a \"b\" c)\"; int x;");
    assert!(has(&p, TokenKind::String, "R\"(a \"b\" c)\""));
    assert!(has(&p, TokenKind::Type, "int"));
}

#[test]
fn csharp_sample_and_verbatim() {
    let p = parts(Lang::CSharp, "#region Foo");
    assert!(has(&p, TokenKind::Keyword, "#region"));
    let p = parts(
        Lang::CSharp,
        "public async Task<int> Run() { var s = $\"x{y}\"; }",
    );
    assert!(has(&p, TokenKind::Keyword, "public"));
    assert!(has(&p, TokenKind::Keyword, "async"));
    assert!(has(&p, TokenKind::Type, "Task"));
    assert!(has(&p, TokenKind::Keyword, "var"));
    assert!(has(&p, TokenKind::String, "$\"x{y}\""));
    let mut lx = Lexer::for_lang(Lang::CSharp);
    let a = lex(&mut lx, "var p = @\"C:\\dir");
    assert!(has(&a, TokenKind::String, "@\"C:\\dir"));
    assert!(lx.in_block());
    let b = lex(&mut lx, "more\"; int x;");
    assert!(has(&b, TokenKind::String, "more\""));
    assert!(has(&b, TokenKind::Type, "int"));
}

#[test]
fn go_sample_and_raw_string() {
    let p = parts(Lang::Go, "func (s *Server) Run(n int) error { return nil }");
    assert!(has(&p, TokenKind::Keyword, "func"));
    assert!(has(&p, TokenKind::Type, "Server"));
    assert!(has(&p, TokenKind::Function, "Run"));
    assert!(has(&p, TokenKind::Type, "int"));
    assert!(has(&p, TokenKind::Type, "error"));
    assert!(has(&p, TokenKind::Keyword, "nil"));
    let mut lx = Lexer::for_lang(Lang::Go);
    let a = lex(&mut lx, "const q = `select *");
    assert!(has(&a, TokenKind::String, "`select *"));
    assert!(lx.in_block());
    let b = lex(&mut lx, "from \\ \"t\" func");
    assert_eq!(b, vec![(Some(TokenKind::String), "from \\ \"t\" func")]);
    let c = lex(&mut lx, "`; x := 1 // n");
    assert!(has(&c, TokenKind::String, "`"));
    assert!(has(&c, TokenKind::Number, "1"));
    assert!(has(&c, TokenKind::Comment, "// n"));
    assert!(!lx.in_block());
}

#[test]
fn swift_sample() {
    let p = parts(
        Lang::Swift,
        "@objc func f(_ x: Int) -> String { guard let y = x else { nil } }",
    );
    assert!(has(&p, TokenKind::Function, "@objc"));
    assert!(has(&p, TokenKind::Keyword, "func"));
    assert!(has(&p, TokenKind::Keyword, "guard"));
    assert!(has(&p, TokenKind::Type, "Int"));
    assert!(has(&p, TokenKind::Type, "String"));
    let p = parts(Lang::Swift, "#if DEBUG");
    assert!(has(&p, TokenKind::Keyword, "#if"));
    let mut lx = Lexer::for_lang(Lang::Swift);
    lex(&mut lx, "let s = \"\"\"");
    assert!(lx.in_block());
}

#[test]
fn scala_sample() {
    let p = parts(
        Lang::Scala,
        "@tailrec def go(xs: List[Int]): Option[Int] = None // x",
    );
    assert!(has(&p, TokenKind::Function, "@tailrec"));
    assert!(has(&p, TokenKind::Keyword, "def"));
    assert!(has(&p, TokenKind::Function, "go"));
    assert!(has(&p, TokenKind::Type, "List"));
    assert!(has(&p, TokenKind::Type, "Option"));
    assert!(has(&p, TokenKind::Type, "None"));
    let mut lx = Lexer::for_lang(Lang::Scala);
    lex(&mut lx, "val s = \"\"\"a");
    assert!(lx.in_block());
    lex(&mut lx, "b\"\"\"");
    assert!(!lx.in_block());
}

#[test]
fn dart_sample() {
    let p = parts(
        Lang::Dart,
        "@override Future<void> build(BuildContext c) async { final n = 'a'; }",
    );
    assert!(has(&p, TokenKind::Function, "@override"));
    assert!(has(&p, TokenKind::Type, "Future"));
    assert!(has(&p, TokenKind::Type, "void"));
    assert!(has(&p, TokenKind::Function, "build"));
    assert!(has(&p, TokenKind::Keyword, "async"));
    assert!(has(&p, TokenKind::Keyword, "final"));
    assert!(has(&p, TokenKind::String, "'a'"));
    let mut lx = Lexer::for_lang(Lang::Dart);
    lex(&mut lx, "var s = '''x");
    assert!(lx.in_block());
}

#[test]
fn php_sample() {
    let p = parts(Lang::Php, "<?php");
    assert!(has(&p, TokenKind::Keyword, "<?php"));
    let p = parts(
        Lang::Php,
        "public function run(int $n): string { return $this->x; } # note",
    );
    assert!(has(&p, TokenKind::Keyword, "function"));
    assert!(has(&p, TokenKind::Type, "int"));
    assert!(has(&p, TokenKind::Type, "string"));
    assert!(has(&p, TokenKind::Comment, "# note"));
    // `$var` is a plain identifier: it stays inside an unhighlighted token
    // rather than being split into an operator and a word.
    assert!(p.iter().any(|(k, s)| k.is_none() && s.contains("$n")));
    let p = parts(Lang::Php, "#[Attribute] echo 'hi'; ?>");
    assert!(has(&p, TokenKind::Keyword, "echo"));
    assert!(has(&p, TokenKind::String, "'hi'"));
    assert!(has(&p, TokenKind::Keyword, "?>"));
    assert!(!p.iter().any(|(k, _)| *k == Some(TokenKind::Comment)));
}

#[test]
fn groovy_sample() {
    let p = parts(Lang::Groovy, "def x = 'a'; @Grab('g:a:1') class Foo {}");
    assert!(has(&p, TokenKind::Keyword, "def"));
    assert!(has(&p, TokenKind::String, "'a'"));
    assert!(has(&p, TokenKind::Function, "@Grab"));
    assert!(has(&p, TokenKind::Keyword, "class"));
    let mut lx = Lexer::for_lang(Lang::Groovy);
    lex(&mut lx, "def s = '''a");
    assert!(lx.in_block());
}
