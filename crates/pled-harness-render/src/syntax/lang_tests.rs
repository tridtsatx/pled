use super::*;

#[test]
fn detects_by_extension() {
    assert_eq!(detect_lang("src/main.rs"), Some(Lang::Rust));
    assert_eq!(detect_lang("b/src/main.rs"), Some(Lang::Rust));
    assert_eq!(detect_lang("a/lib/mod.rs"), Some(Lang::Rust));
    assert_eq!(detect_lang("test.py"), Some(Lang::Python));
    assert_eq!(detect_lang("app.tsx"), Some(Lang::TypeScript));
    assert_eq!(detect_lang("app.js"), Some(Lang::TypeScript));
    assert_eq!(detect_lang("data.json"), Some(Lang::Json));
    assert_eq!(detect_lang("Cargo.toml"), Some(Lang::Toml));
    assert_eq!(detect_lang("ci.yml"), Some(Lang::Yaml));
    assert_eq!(detect_lang("run.sh"), Some(Lang::Bash));
    assert_eq!(detect_lang("README.md"), Some(Lang::Markdown));
}

#[test]
fn detects_by_info_string() {
    assert_eq!(detect_lang("rust"), Some(Lang::Rust));
    assert_eq!(detect_lang("python"), Some(Lang::Python));
    assert_eq!(detect_lang("python3"), Some(Lang::Python));
    assert_eq!(detect_lang("ts"), Some(Lang::TypeScript));
    assert_eq!(detect_lang("javascript"), Some(Lang::TypeScript));
    assert_eq!(detect_lang("json"), Some(Lang::Json));
    assert_eq!(detect_lang("toml"), Some(Lang::Toml));
    assert_eq!(detect_lang("yaml"), Some(Lang::Yaml));
    assert_eq!(detect_lang("bash"), Some(Lang::Bash));
    assert_eq!(detect_lang("sh"), Some(Lang::Bash));
    assert_eq!(detect_lang("markdown"), Some(Lang::Markdown));
    assert_eq!(detect_lang("http"), Some(Lang::Http));
    assert_eq!(detect_lang("rest"), Some(Lang::Http));
    assert_eq!(detect_lang("api.http"), Some(Lang::Http));
    // Info strings carry flags after the language.
    assert_eq!(detect_lang("rust,no_run"), Some(Lang::Rust));
    assert_eq!(detect_lang("python {linenos}"), Some(Lang::Python));
}

#[test]
fn detects_special_file_names() {
    assert_eq!(detect_lang(".bashrc"), Some(Lang::Bash));
    assert_eq!(detect_lang("/home/u/.zshrc"), Some(Lang::Bash));
    assert_eq!(detect_lang("Cargo.lock"), Some(Lang::Toml));
}

#[test]
fn unknown_is_none_not_an_error() {
    assert_eq!(detect_lang(""), None);
    assert_eq!(detect_lang("   "), None);
    assert_eq!(detect_lang("main.zig"), None);
    assert_eq!(detect_lang("haskell"), None);
    assert_eq!(detect_lang("/dev/null"), None);
    assert_eq!(detect_lang("Makefile"), None);
    assert_eq!(detect_lang("x."), None);
}

#[test]
fn detects_c_family_extensions() {
    let cases = [
        ("A.java", Lang::Java),
        ("a.kt", Lang::Kotlin),
        ("build.gradle.kts", Lang::Kotlin),
        ("x.kts", Lang::Kotlin),
        ("main.c", Lang::C),
        ("util.h", Lang::C),
        ("a.cpp", Lang::Cpp),
        ("a.cc", Lang::Cpp),
        ("a.cxx", Lang::Cpp),
        ("a.hpp", Lang::Cpp),
        ("a.hh", Lang::Cpp),
        ("a.hxx", Lang::Cpp),
        ("Program.cs", Lang::CSharp),
        ("main.go", Lang::Go),
        ("App.swift", Lang::Swift),
        ("Main.scala", Lang::Scala),
        ("x.sc", Lang::Scala),
        ("main.dart", Lang::Dart),
        ("index.php", Lang::Php),
        ("a.groovy", Lang::Groovy),
        ("b/app/build.gradle", Lang::Groovy),
    ];
    for (path, lang) in cases {
        assert_eq!(detect_lang(path), Some(lang), "{path}");
    }
}

#[test]
fn detects_c_family_info_strings() {
    let cases = [
        ("java", Lang::Java),
        ("kotlin", Lang::Kotlin),
        ("kt", Lang::Kotlin),
        ("c", Lang::C),
        ("c++", Lang::Cpp),
        ("cpp", Lang::Cpp),
        ("csharp", Lang::CSharp),
        ("cs", Lang::CSharp),
        ("golang", Lang::Go),
        ("go", Lang::Go),
        ("swift", Lang::Swift),
        ("scala", Lang::Scala),
        ("dart", Lang::Dart),
        ("php", Lang::Php),
        ("groovy", Lang::Groovy),
        ("gradle", Lang::Groovy),
        ("java,ignore", Lang::Java),
    ];
    for (info, lang) in cases {
        assert_eq!(detect_lang(info), Some(lang), "{info}");
    }
}

#[test]
fn detects_web_and_scripting_languages() {
    let cases = [
        ("/tmp/rust-deck/index.html", Lang::Html),
        ("b/public/page.HTM", Lang::Html),
        ("icon.svg", Lang::Html),
        ("pom.xml", Lang::Html),
        ("a/styles/site.css", Lang::Css),
        ("theme.scss", Lang::Css),
        ("app/models/user.rb", Lang::Ruby),
        ("Gemfile", Lang::Ruby),
        ("Rakefile", Lang::Ruby),
        ("db/schema.sql", Lang::Sql),
        ("html", Lang::Html),
        ("css", Lang::Css),
        ("ruby", Lang::Ruby),
        ("sql", Lang::Sql),
    ];
    for (path, lang) in cases {
        assert_eq!(detect_lang(path), Some(lang), "{path}");
    }
}

/// Every extension the GUI's diff and code views are expected to highlight.
#[test]
fn common_extensions_all_resolve() {
    let cases = [
        ("a.ts", Lang::TypeScript),
        ("a.tsx", Lang::TypeScript),
        ("a.js", Lang::TypeScript),
        ("a.json", Lang::Json),
        ("a.toml", Lang::Toml),
        ("a.yaml", Lang::Yaml),
        ("a.yml", Lang::Yaml),
        ("a.md", Lang::Markdown),
        ("a.sh", Lang::Bash),
        ("a.py", Lang::Python),
        ("a.go", Lang::Go),
        ("a.rs", Lang::Rust),
        ("a.c", Lang::C),
        ("a.cpp", Lang::Cpp),
        ("a.java", Lang::Java),
        ("a.kt", Lang::Kotlin),
        ("a.swift", Lang::Swift),
        ("a.rb", Lang::Ruby),
        ("a.php", Lang::Php),
        ("a.sql", Lang::Sql),
        ("a.html", Lang::Html),
        ("a.css", Lang::Css),
    ];
    for (path, lang) in cases {
        assert_eq!(detect_lang(path), Some(lang), "{path}");
    }
}
