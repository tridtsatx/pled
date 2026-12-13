use serde_json::json;

use super::*;

/// The call's working directory: absolute on every OS (`/tmp/work`,
/// `C:\Users\..\Temp\work`); the paths are lexical, nothing is touched.
fn work() -> PathBuf {
    std::env::temp_dir().join("work")
}

/// The root of `work()`: `/` or `C:\`.
fn root() -> PathBuf {
    work()
        .ancestors()
        .last()
        .expect("a path has a root")
        .to_path_buf()
}

fn s(path: impl AsRef<Path>) -> String {
    path.as_ref().to_string_lossy().into_owned()
}

fn paths(input: Value) -> Vec<String> {
    call_targets(&input, &work()).paths
}

#[test]
fn every_file_is_found_whatever_the_argument_shape() {
    assert_eq!(
        paths(json!({ "path": "a.rs", "content": "x" })),
        [s(work().join("a.rs"))]
    );
    // multi_edit: one entry per file, no top-level path.
    assert_eq!(
        paths(json!({ "files": [
            { "path": "a.rs", "ops": [{ "op": "delete", "start": "1#ab" }] },
            { "path": "b/c.rs", "ops": [] },
            { "path": "./a.rs", "ops": [] }
        ] })),
        [s(work().join("a.rs")), s(work().join("b").join("c.rs"))]
    );
    // batch: the paths of its ops' inputs, in order.
    assert_eq!(
        paths(json!({ "ops": [
            { "tool": "read", "input": { "path": "x.rs" } },
            { "tool": "grep", "input": { "pattern": "p", "paths": ["y", "z"] } }
        ] })),
        [
            s(work().join("x.rs")),
            s(work().join("y")),
            s(work().join("z"))
        ]
    );
    assert_eq!(paths(json!({ "file_path": "f" })), [s(work().join("f"))]);
    assert!(paths(json!({ "command": "ls" })).is_empty());

    // edit across files: the glob, its files unknown until it runs.
    let glob = call_targets(
        &json!({ "files": "src/**/*.rs", "old_string": "a", "new_string": "b" }),
        &work(),
    );
    assert_eq!(glob.globs, ["src/**/*.rs"]);
    assert!(glob.paths.is_empty());
}

/// A guard compares absolute paths: `../`, `./` and absolute spellings of one
/// file are one path.
#[test]
fn paths_are_absolute_and_normalized_against_the_cwd() {
    let env = s(work().join(".env"));
    let other = s(root().join("etc").join(".").join("passwd"));
    assert_eq!(
        paths(json!({ "paths": ["src/../.env", env, "./.env", other, "../../../../../../../x"] })),
        [
            s(work().join(".env")),
            s(root().join("etc").join("passwd")),
            s(root().join("x"))
        ]
    );
}

/// How a model writes a Windows path: either separator, any drive-letter case,
/// MSYS `/c/...`, or `/x` meaning the call's drive. One file, one entry.
#[cfg(windows)]
#[test]
fn model_spellings_of_a_windows_path_are_one_file() {
    let cwd = Path::new(r"C:\Work");
    let found = |input: Value| call_targets(&input, cwd).paths;
    assert_eq!(
        found(
            json!({ "paths": ["sub/a.rs", r"C:\Work\sub\a.rs", "c:/work/SUB/a.rs", "/c/Work/sub/a.rs"] })
        ),
        [r"C:\Work\sub\a.rs"]
    );
    assert_eq!(found(json!({ "path": "/etc/passwd" })), [r"C:\etc\passwd"]);
    assert_eq!(found(json!({ "path": "D:/x/../y" })), [r"D:\y"]);
}

/// Nothing is cut: a guard checking `paths` sees the thousandth file and a
/// path nested past any fixed depth.
#[test]
fn the_list_is_complete_at_any_size_and_depth() {
    let many: Vec<_> = (0..1000)
        .map(|i| json!({ "path": format!("f{i}") }))
        .collect();
    let found = paths(json!({ "files": many }));
    assert_eq!(found.len(), 1000);
    assert_eq!(found[999], s(work().join("f999")));

    let mut deep = json!({ "path": "deep" });
    for _ in 0..200 {
        deep = json!({ "next": deep });
    }
    assert_eq!(paths(deep), [s(work().join("deep"))]);
}
