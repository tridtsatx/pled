use super::*;

fn edits(command: &str) -> bool {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("src")).expect("mkdir");
    std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").expect("write");
    edits_files_in_place(command, dir.path())
}

#[test]
fn in_place_editors_are_recognised() {
    for command in [
        "sed -i 's/a/b/' src/main.rs",
        "sed -i.bak -e 's/a/b/' src/main.rs",
        "sed -Ei 's/a+/b/' src/main.rs",
        "sed --in-place=.orig 's/a/b/' src/main.rs",
        "gsed -ni '/x/p' src/main.rs",
        "perl -pi -e 's/a/b/' src/main.rs",
        "perl -0pi -e 's/a\\nb/c/' src/main.rs",
        "perl -i.bak -pe 's/a/b/' src/main.rs",
        "ruby -pi -e 'gsub(/a/, \"b\")' src/main.rs",
        "gawk -i inplace '{print}' src/main.rs",
        "awk -iinplace '{print}' src/main.rs",
        "ed -s src/main.rs <<'EOF'\n1d\nw\nq\nEOF",
        "ex -sc '%s/a/b/g|x' src/main.rs",
        "python3 -c \"import pathlib; p=pathlib.Path('src/main.rs'); p.write_text(p.read_text().replace('a','b'))\"",
        "python3 - <<'EOF'\ns=open('src/main.rs').read()\nopen('src/main.rs','w').write(s.replace('a','b'))\nEOF",
        "node -e \"require('fs').writeFileSync('src/main.rs', 'x')\"",
        "cat > src/main.rs <<'EOF'\nfn main() {}\nEOF",
        "echo 'mod x;' >> src/main.rs",
        "printf 'x' > ./src/main.rs",
        "jq . a.json | sponge src/main.rs",
        "sed 's/a/b/' src/main.rs > src/main.rs.tmp && mv src/main.rs.tmp src/main.rs",
        "cd . && sudo sed -i 's/a/b/' src/main.rs",
        "bash -c \"sed -i 's/a/b/' src/main.rs\"",
        "find src -name '*.rs' -exec sed -i 's/a/b/' {} +",
        "grep -l a -r src | xargs sed -i 's/a/b/'",
    ] {
        assert!(edits(command), "should hint: {command}");
    }
}

#[test]
fn readers_and_new_files_are_left_alone() {
    for command in [
        "sed -n '1,20p' src/main.rs",
        "sed 's/a/b/' src/main.rs",
        "sed -e 's/i/x/' src/main.rs",
        "perl -ne 'print if /i/' src/main.rs",
        "perl -lne 'print' src/main.rs",
        "awk '{print $1}' src/main.rs",
        "python3 -c \"print(open('src/main.rs').read())\"",
        "python3 -c \"import sys; sys.stdout.write('x')\"",
        "node -e \"console.log(1)\"",
        "cat src/main.rs",
        "echo hi > /dev/null",
        "cat > src/new.rs <<'EOF'\nfn x() {}\nEOF",
        "cargo test > src/main.rs.log",
        "git diff",
        "rg -n foo src",
        // Ruby's `-r<lib>` takes the rest of the bundle as the library name.
        "ruby -rtime -e 'puts Time.now' src/main.rs",
        "ruby -rdigest -ne 'puts $_' src/main.rs",
    ] {
        assert!(!edits(command), "should not hint: {command}");
    }
}

/// Files outside the workspace are the shell's business: a log in /tmp is
/// not a source file the agent should have edited with `edit`.
#[test]
fn writes_outside_the_workspace_get_no_hint() {
    let outside = tempfile::NamedTempFile::new().expect("temp file");
    let path = outside.path().display();
    for command in [
        format!("cargo test 2>&1 | tee {path}"),
        format!("echo done > {path}"),
        format!("printf x >> {path}"),
        format!("sed -i 's/a/b/' {path}"),
        format!("sed -i -e 's/a/b/' {path}"),
        format!("perl -pi -e 's/a/b/' {path}"),
        format!("gawk -i inplace '{{print}}' {path}"),
        format!("ed -s {path} <<'EOF'\n1d\nw\nq\nEOF"),
        format!("ex -sc '%s/a/b/g|x' {path}"),
        format!("python3 -c \"open('{path}','w').write('x')\""),
        format!("node -e \"require('fs').writeFileSync('{path}', 'x')\""),
        format!("python3 - <<'EOF'\nopen('{path}','w').write('x')\nEOF"),
    ] {
        assert!(!edits(&command), "should not hint: {command}");
    }
}

/// A sed script that looks like an absolute path, or a file the command reads
/// from elsewhere (`xargs`, `find -exec {}`), does not hide a workspace edit.
#[test]
fn workspace_edits_with_unplaceable_names_still_get_the_hint() {
    let outside = tempfile::NamedTempFile::new().expect("temp file");
    let path = outside.path().display();
    for command in [
        "sed -i '/foo/d' src/main.rs".to_string(),
        "sed -ni '/x/p' src/main.rs".to_string(),
        format!("sed -i 's/a/b/' {path} src/main.rs"),
        "find . -name '*.rs' -exec perl -pi -e 's/a/b/' {} +".to_string(),
        "ls | xargs sed -i 's/a/b/'".to_string(),
    ] {
        assert!(edits(&command), "should hint: {command}");
    }
}
