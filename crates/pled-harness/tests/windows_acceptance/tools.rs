use std::fmt::Write;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{checked, pled, serve, stop};

// One response per tool: in a single batch the read and its dependent edit could race.
async fn turn(root: &Path, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut script = String::new();
    for (name, args) in calls {
        let input = serde_json::to_string(&args.to_string()).unwrap();
        writeln!(
            script,
            "[[responses]]\nkind = 'tool_calls'\ncalls = [{{ name = '{name}', input = {input} }}]"
        )
        .unwrap();
    }
    script.push_str("[[responses]]\nkind = 'text'\ntext = 'W01 complete'\n");
    let file = root.join("mock.toml");
    fs::write(&file, script).unwrap();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("config.toml"),
        "[sandbox.presets]\nrust = false\n",
    )
    .unwrap();
    let mut cmd = pled(root);
    cmd.env("PLED_MOCK_SCRIPT", file);
    let daemon = serve(root, cmd).await;
    let output = checked(
        pled(root),
        &["run", "--mode", "bypass", "--json", "Exercise the fixture"],
    )
    .await;
    stop(root, daemon).await;
    let stream = String::from_utf8(output.stdout).unwrap();
    let mut results = Vec::new();
    let mut finished = false;
    for line in stream.lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        let event = &mut row["event"];
        if event["kind"] == "tool_call" && event["status"] != "running" {
            results.push(event.take());
        } else if event["kind"] == "assistant"
            && event["complete"] == true
            && event["text"] == "W01 complete"
        {
            finished = true;
        }
    }
    assert!(finished, "no final assistant message: {stream}");
    assert_eq!(results.len(), calls.len(), "{results:#?}");
    for (result, (name, _)) in results.iter().zip(calls) {
        assert_eq!(result["name"], *name, "{result}");
    }
    results
}

#[tokio::test]
async fn mock_turn_edits_long_ntfs_paths_preserves_crlf_and_runs_brush() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("nested folder/".repeat(22));
    fs::create_dir_all(&dir).unwrap();
    let edit = dir.join("edit.txt");
    let write = dir.join("write.txt");
    for path in [&edit, &write] {
        fs::write(path, b"alpha\r\nbeta\r\n").unwrap();
    }
    // Canonicalize supplies the verbatim prefix. The model also sees the same file
    // without that prefix and with different case. No external bash or tr on PATH.
    let results = turn(root, &[
        ("read", json!({"path": edit.canonicalize().unwrap()})),
        ("edit", json!({"path": dir.join("EDIT.txt"), "old_string": "alpha\nbeta", "new_string": "gamma\ndelta"})),
        ("read", json!({"path": write})),
        ("write", json!({"path": write, "content": "one\ntwo\n"})),
        ("bash", json!({"command": "printf '%s' w01 | tr a-z A-Z > brush.out && cat brush.out"})),
    ]).await;
    for result in &results {
        assert_eq!(result["status"], "ok", "{result}");
    }
    assert!(results[0]["preview"].as_str().unwrap().contains("beta"));
    assert_eq!(fs::read(edit).unwrap(), b"gamma\r\ndelta\r\n");
    assert_eq!(fs::read(write).unwrap(), b"one\r\ntwo\r\n");
    assert_eq!(fs::read(root.join("brush.out")).unwrap(), b"W01");
    assert!(results[4]["preview"].as_str().unwrap().contains("W01"));
}

#[tokio::test]
async fn unc_reads_keep_the_share_root_in_both_spellings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // Missing shares fail closed during sandbox resolution, before the tool
    // can open either spelling or fall back to the readable local decoy.
    let share = format!("w01-{}", root.file_name().unwrap().to_string_lossy());
    let local = root.join("127.0.0.1").join(&share);
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("probe.txt"), "wrong root").unwrap();
    let unc = format!(r"\\127.0.0.1\{share}\probe.txt");
    let verbatim = format!(r"\\?\UNC\127.0.0.1\{share}\probe.txt");
    let results = turn(
        root,
        &[
            ("read", json!({"path": unc})),
            ("read", json!({"path": verbatim})),
        ],
    )
    .await;
    for (result, path) in results.iter().zip([unc, verbatim]) {
        let error = fs::metadata(&path).unwrap_err();
        assert_eq!(result["status"], "denied", "{result}");
        assert!(
            result["preview"].as_str().unwrap().contains(&share),
            "{result}"
        );
        let code = error.raw_os_error().unwrap();
        let reason = pled_harness_sandbox::resolve_path(Path::new(&path)).unwrap_err();
        assert!(
            reason.to_string().contains(&format!("(os error {code})")),
            "{reason}"
        );
    }

    // Optional positive round trip on an existing, writable loopback share.
    if let Ok(name) = std::env::var("W01_UNC_SHARE") {
        assert!(!name.is_empty() && !name.contains(['/', '\\', ':']));
        let share = format!(r"\\127.0.0.1\{name}");
        let dir = tempfile::tempdir_in(share).unwrap();
        let file = dir.path().join("probe.txt");
        fs::write(&file, "from share\r\n").unwrap();
        let extended = format!(
            r"\\?\UNC\{}",
            file.to_str().unwrap().trim_start_matches('\\')
        );
        let results = turn(
            dir.path(),
            &[
                ("read", json!({"path": extended})),
                (
                    "edit",
                    json!({"path": file, "old_string": "from share", "new_string": "edited"}),
                ),
            ],
        )
        .await;
        assert!(
            results[0]["preview"]
                .as_str()
                .unwrap()
                .contains("from share")
        );
        assert_eq!(results[1]["status"], "ok", "{results:?}");
        assert_eq!(fs::read(file).unwrap(), b"edited\r\n");
    }
}
