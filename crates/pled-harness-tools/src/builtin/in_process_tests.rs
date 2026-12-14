use super::*;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.rs"), "x\ny\n").expect("write");
    std::fs::write(dir.path().join("b.rs"), "z\n").expect("write");
    std::fs::write(
        dir.path().join("data.json"),
        "{\"items\":[{\"n\":\"b\"},{\"n\":\"a\"}]}",
    )
    .expect("write");
    dir
}

#[tokio::test]
async fn bash_fast_path_only_takes_clean_pipelines() {
    let dir = fixture();
    let took = try_in_process("wc -l a.rs | sort -n", dir.path()).await;
    let out = took.expect("pure pipeline runs in-process");
    assert_eq!(out.stdout, b"2 a.rs\n");

    let names = try_in_process("jq -r '.items[].n' data.json | sort", dir.path())
        .await
        .expect("jq and sort compose");
    assert_eq!(names.stdout, b"a\nb\n");

    assert!(
        try_in_process("wc -l *.rs", dir.path()).await.is_none(),
        "globs go to the shell"
    );
    assert!(try_in_process("wc -l a.rs > o", dir.path()).await.is_none());
    assert!(try_in_process("cargo test", dir.path()).await.is_none());
    // Only the text filters: file-changing and listing utilities stay with the real shell.
    for cmd in [
        "rm a.rs",
        "cat a.rs",
        "ls",
        "grep x a.rs",
        "echo hi",
        "sleep 0",
        "wc $HOME",
        "wc a.rs; wc b.rs",
    ] {
        assert!(try_in_process(cmd, dir.path()).await.is_none(), "{cmd}");
    }
    assert!(dir.path().join("a.rs").exists());
    assert!(
        try_in_process("wc -l missing", dir.path()).await.is_none(),
        "failures re-run for real"
    );
    assert!(
        try_in_process("sort -z a.rs", dir.path()).await.is_none(),
        "unsupported flags fall back"
    );
    assert!(
        try_in_process("sort", dir.path()).await.is_none(),
        "no input falls back"
    );

    let diff = try_in_process("diff a.rs b.rs", dir.path())
        .await
        .expect("diff");
    assert_eq!(diff.code, 1);
    let (content, preview) = render_for_bash(&diff);
    assert!(content.ends_with("[exit code 1]"), "{content}");
    assert!(!preview.is_empty());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn bash_pipeline_matches_normal_execution_across_the_output_limit() {
    use std::sync::Arc;

    use serde_json::json;

    use crate::Tool;
    use crate::builtin::bash::{BashInput, BashTool, run_authorized};
    use crate::test_support::{StubToolHost, stub_ctx};

    let dir = fixture();
    let mut ctx = stub_ctx(Arc::new(StubToolHost {
        tasks: Some(pled_harness_exec::TaskManager::new(
            dir.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        )),
        ..Default::default()
    }));
    ctx.cwd = dir.path().to_path_buf();
    let bash = BashTool::default();
    for size in [5_000_000, 4_194_304, 4_194_305] {
        // Repeated complete lines keep `uniq -c` small even at the byte boundary.
        let mut data = vec![b'x'; size];
        for line in data.chunks_mut(1024) {
            *line.last_mut().unwrap() = b'\n';
        }
        std::fs::write(dir.path().join("data"), data).unwrap();
        for command in [
            format!("head -c {size} data | wc -c"),
            format!("head -c {size} data | sha256sum"),
            format!("head -c {size} data | md5sum"),
            "sort data | uniq -c".to_owned(),
        ] {
            let input = json!({ "command": command });
            let args: BashInput = serde_json::from_value(input.clone()).unwrap();
            let normal = run_authorized(args, &ctx, None).await.unwrap();
            assert!(!normal.is_error, "{command}: {}", normal.content);
            let actual = bash.call(input, &ctx).await.unwrap();
            assert_eq!(actual.content, normal.content, "{command}, {size} bytes");
            assert_eq!(actual.output_task.is_some(), size > 4_194_304, "{command}");
        }
    }
}

/// An input the in-process run only saw the start of must not be counted as the whole:
/// the pipeline falls back to the real shell.
#[tokio::test]
async fn incomplete_input_falls_back_instead_of_a_count() {
    let dir = fixture();
    std::fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    assert!(
        try_in_process("head -c 5000000 data | wc -c", dir.path())
            .await
            .is_none()
    );
}

#[tokio::test]
async fn final_output_keeps_its_cap_marker_and_exit_code() {
    let dir = fixture();
    std::fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    for size in [4_194_304, 4_194_305, 5_000_000] {
        let cmd = format!("head -c 1 data | head -q -c {} - data", size - 1);
        let out = try_in_process(&cmd, dir.path()).await.unwrap();
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout.len(), 4_194_304);
        assert_eq!(out.stderr.contains("truncated"), size > 4_194_304);
    }
    for (command, code) in [
        ("head -c 3145729 data | base64 -w 0", 0),
        ("head -c 1 data | diff - data", 1),
    ] {
        let out = try_in_process(command, dir.path()).await.unwrap();
        assert_eq!(out.stdout.len(), 4_194_304);
        let (text, _) = render_for_bash(&out);
        assert!(text.contains("output truncated at 4194304 bytes"));
        assert!(text.ends_with(&format!("[exit code {code}]")));
    }
}
