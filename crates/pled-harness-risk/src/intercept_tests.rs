use super::*;

fn tool_of(command: &str) -> Option<&'static str> {
    intercept(command, |_| true).map(|i| i.tool)
}

#[test]
fn plain_reads_searches_and_listings_point_at_the_tool() {
    for (command, tool) in [
        ("cat src/main.rs", "read"),
        ("cat a.txt b.txt", "read"),
        ("head -n 20 Cargo.toml", "read"),
        ("head -20 Cargo.toml", "read"),
        ("tail -n +5 log.txt", "read"),
        ("less README.md", "read"),
        ("/usr/bin/cat file", "read"),
        ("sed -n '10,20p' src/lib.rs", "read"),
        ("sed -n 5p f", "read"),
        ("sed -n '3,$p' f", "read"),
        ("grep -rn TODO src", "grep"),
        ("grep foo file.txt", "grep"),
        ("grep -e foo file.txt", "grep"),
        ("egrep 'a|b' file", "grep"),
        ("rg TODO", "grep"),
        ("rg -n \"fn main\" crates", "grep"),
        ("ag foo", "grep"),
        ("LC_ALL=C grep foo file", "grep"),
        ("rg --files", "glob"),
        ("find . -name '*.rs'", "glob"),
        ("find src -type f -maxdepth 2", "glob"),
        ("fd foo", "glob"),
        ("ls -R src", "glob"),
        ("ls -lR", "glob"),
        ("ls --recursive", "glob"),
    ] {
        assert_eq!(tool_of(command), Some(tool), "{command:?}");
    }
}

#[test]
fn anything_chained_piped_redirected_or_computed_runs() {
    for command in [
        // pipes and chains: the shell is doing the work
        "cat a.txt | wc -l",
        "grep foo file | head",
        "cd src && cat main.rs",
        "cat a; cat b",
        "cat a && cat b",
        "cat a || true",
        "cat a &",
        "cat a\ncat b",
        "git log | grep fix",
        // redirects, heredocs, substitutions, subshells
        "cat a > b",
        "cat a 2>/dev/null",
        "cat <<EOF\nhi\nEOF",
        "cat < in.txt",
        "echo $(cat f)",
        "echo `cat f`",
        "(cat f)",
        "{ cat f; }",
        "cat <(ls)",
        // control flow
        "for f in *; do cat $f; done",
        "for f do cat x done",
        "if grep -q x f; then echo y; fi",
        "while read l; do cat $l; done",
        "! cat f",
        // computed operands
        "cat \"$FILE\"",
        "cat $HOME/.bashrc",
        "cat *.rs",
        "sed -n '1,5p' $F",
        // stdin readers and streams
        "cat",
        "cat -",
        "head -n 5",
        "grep foo",
        "grep -v foo",
        "tail -f app.log",
        "tail -F app.log",
        "tail -n 20 -f app.log",
        "rg",
        // editing and acting
        "sed -i 's/a/b/' f",
        "sed -n -i 5p f",
        "sed -e 's/a/b/' f",
        "sed -n '/a/,/b/p' f",
        "sed 's/a/b/' f",
        "find . -name '*.tmp' -delete",
        "find . -type f -exec rm {} \\;",
        "find . -name x -print0",
        "find . -newer ref",
        "find",
        "ls",
        "ls -la src",
        "fd",
        // unreadable / unrelated
        "cat \"unterminated",
        "echo cat file",
        "git show HEAD:README.md",
        "cargo test",
        "",
        "   ",
    ] {
        assert_eq!(tool_of(command), None, "{command:?} must run");
    }
}

#[test]
fn the_tool_must_be_available() {
    assert!(intercept("cat f", |name| name == "read").is_some());
    assert!(intercept("cat f", |name| name == "grep").is_none());
    assert!(intercept("grep -r x .", |name| name == "read").is_none());
    assert!(intercept("find . -name x", |_| false).is_none());
}

/// Only a lone `cat` of one plain path runs as `read`; anything a shell would expand,
/// several files, flags and other programs run as written.
#[test]
fn a_plain_cat_names_its_file() {
    assert_eq!(plain_cat("cat src/main.rs").as_deref(), Some("src/main.rs"));
    assert_eq!(
        plain_cat("/usr/bin/cat README.md").as_deref(),
        Some("README.md")
    );
    for command in [
        "cat a b",
        "cat -n f",
        "cat",
        "cat $HOME/f",
        "cat '*.rs'",
        "cat ~/f",
        "cat f | wc -l",
        "cat f > g",
        "head f",
        "echo cat f",
    ] {
        assert_eq!(plain_cat(command), None, "{command:?}");
    }
}

#[test]
fn the_message_names_the_tool() {
    let hit = intercept("grep -rn x .", |_| true).expect("intercepted");
    assert_eq!(hit.tool, "grep");
    assert!(hit.message.contains("`grep` tool"));
    assert!(
        intercept("cat f", |_| true)
            .unwrap()
            .message
            .contains("`read`")
    );
}
