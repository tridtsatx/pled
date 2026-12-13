use std::fs;

use super::{PipelineError, Stage, parse, run_pipeline};

fn tmp() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a.rs"), "x\ny\n").expect("write");
    fs::write(dir.path().join("b.rs"), "z\n").expect("write");
    fs::write(dir.path().join("c.txt"), "q\n").expect("write");
    fs::write(dir.path().join(".hid.rs"), "h\n").expect("write");
    fs::write(dir.path().join("nums.txt"), "3\n1\n2\n").expect("write");
    fs::create_dir(dir.path().join("sub")).expect("mkdir");
    fs::write(dir.path().join("sub/1.txt"), "s\n").expect("write");
    dir
}

#[test]
fn parses_stages_with_quoting() {
    let dir = tmp();
    let stages = parse("wc -l a.rs | sort -n", dir.path(), false).expect("parse");
    assert_eq!(
        stages,
        vec![
            Stage {
                name: "wc".into(),
                args: vec!["-l".into(), "a.rs".into()]
            },
            Stage {
                name: "sort".into(),
                args: vec!["-n".into()]
            },
        ]
    );
    let stages = parse("sed 's/a b/c|d/' \"f g\" 'it'\\''s'", dir.path(), false).expect("parse");
    assert_eq!(stages[0].args, vec!["s/a b/c|d/", "f g", "it's"]);
    let stages =
        parse("sed 's/.*/x/' f", dir.path(), false).expect("quoted glob chars are literal");
    assert_eq!(stages[0].args[0], "s/.*/x/");
    let stages = parse("tr '' x", dir.path(), false).expect("empty arg");
    assert_eq!(stages[0].args, vec!["", "x"]);
}

#[test]
fn rejects_what_a_pipeline_cannot_express() {
    let dir = tmp();
    for bad in [
        "wc -l a > out",
        "wc < a",
        "wc -l $HOME",
        "wc -l \"$x\"",
        "wc && wc",
        "wc || wc",
        "wc; wc",
        "wc -l `x`",
        "wc -l $(x)",
        "wc &",
        "(wc)",
        "wc ~/x",
        "wc -l a |",
        "| wc",
        "wc 'a",
        "wc \"a",
        "",
        "wc\nwc",
    ] {
        assert!(
            parse(bad, dir.path(), true).is_err(),
            "should reject {bad:?}"
        );
    }
    assert!(matches!(
        parse("not-a-utility -la", dir.path(), true),
        Err(PipelineError::UnknownUtility(name)) if name == "not-a-utility"
    ));
    assert!(matches!(
        parse("FOO=1 wc", dir.path(), true),
        Err(PipelineError::UnknownUtility(_))
    ));
}

#[test]
fn expands_globs_only_when_asked() {
    let dir = tmp();
    let stages = parse("wc -l *.rs", dir.path(), true).expect("parse");
    assert_eq!(stages[0].args, vec!["-l", "a.rs", "b.rs"]);
    let stages = parse("wc sub/*.txt", dir.path(), true).expect("parse");
    assert_eq!(stages[0].args, vec!["sub/1.txt"]);
    let stages = parse("wc ?.txt", dir.path(), true).expect("parse");
    assert_eq!(stages[0].args, vec!["c.txt"]);
    assert!(matches!(
        parse("wc *.rs", dir.path(), false),
        Err(PipelineError::Glob(_))
    ));
    assert!(matches!(
        parse("wc *.zzz", dir.path(), true),
        Err(PipelineError::Glob(_))
    ));
}

#[test]
fn runs_pipelines_end_to_end() {
    let dir = tmp();
    let run = |cmd: &str| {
        let stages = parse(cmd, dir.path(), true).expect("parse");
        run_pipeline(&stages, None, dir.path())
    };
    assert_eq!(
        String::from_utf8_lossy(&run("sort -n nums.txt | head -n 2").stdout),
        "1\n2\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&run("sort nums.txt | wc -l").stdout),
        "3\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&run("wc -l *.rs | sort -n").stdout),
        "1 b.rs\n2 a.rs\n3 total\n"
    );
}

#[test]
fn oversized_intermediate_output_never_reaches_wc() {
    let dir = tmp();
    fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    for cmd in [
        "head -c 5000000 data | wc -c",
        "head -c 1 data | diff - data | wc -c",
        "seq 1000000 | wc -c",
        "echo data | xargs cat | wc -c",
    ] {
        let stages = parse(cmd, dir.path(), false).unwrap();
        let out = run_pipeline(&stages, None, dir.path());
        assert!(!out.is_benign(), "{cmd}: {out:?}");
        assert_ne!(out.code, 0);
        assert!(out.stdout.is_empty());
        assert!(out.stderr.contains("pipeline"), "{}", out.stderr);
    }
}

#[test]
fn shell_sink_receives_the_entire_stream() {
    let dir = tmp();
    fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    let mut sink = tempfile::tempfile().unwrap();
    let out = crate::run_streaming(
        "head",
        &["-c".into(), "5000000".into(), "data".into()],
        None,
        dir.path(),
        &mut sink,
    );
    assert_eq!(sink.metadata().unwrap().len(), 5_000_000);
    assert_eq!(out.code, 0);
    assert!(out.stderr.is_empty());
}

#[test]
fn find_dropping_a_whole_record_is_also_incomplete() {
    let dir = tmp();
    let name = "f".repeat(200);
    fs::write(dir.path().join(&name), "").unwrap();
    let mut args = vec![name; 220];
    args.extend(vec!["-print".into(); 100]);
    let stages = [
        Stage {
            name: "find".into(),
            args,
        },
        Stage {
            name: "wc".into(),
            args: vec!["-l".into()],
        },
    ];
    let out = run_pipeline(&stages, None, dir.path());
    assert!(!out.is_benign());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains("find"));
}

#[test]
fn incomplete_walk_does_not_report_a_partial_match_count() {
    let dir = tmp();
    let mut path = dir.path().to_owned();
    for _ in 0..65 {
        path.push("d");
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("deep"), "x\n").unwrap();
    let stages = parse("grep -r x . | wc -l", dir.path(), false).unwrap();
    let out = run_pipeline(&stages, None, dir.path());
    assert!(!out.is_benign());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains("grep"));
}

#[test]
fn failures_are_reported_per_stage() {
    let dir = tmp();
    let stages = parse("wc -l missing.txt | sort", dir.path(), true).expect("parse");
    let out = run_pipeline(&stages, None, dir.path());
    assert_eq!(out.code, 0);
    assert_eq!(out.failure, Some(("wc".to_string(), 1)));
    assert!(out.stderr.contains("missing.txt"), "{}", out.stderr);
    assert!(!out.is_benign());

    let stages = parse("diff a.rs b.rs", dir.path(), true).expect("parse");
    let out = run_pipeline(&stages, None, dir.path());
    assert_eq!(out.code, 1);
    assert!(out.is_benign());

    let stages = parse("sort", dir.path(), true).expect("parse");
    let out = run_pipeline(&stages, None, dir.path());
    assert_eq!(out.code, 2, "a stage without input is a usage error");
}
