use std::io::Write;

use crate::test_util::{ok, sh};

#[test]
fn collected_output_is_bounded_and_whole_lines() {
    let out = crate::run("yes", &[], None, std::path::Path::new("."));
    assert_eq!(out.code, 0);
    assert!(out.stdout.len() <= crate::MAX_OUTPUT_BYTES);
    assert!(out.stdout.len() > crate::MAX_OUTPUT_BYTES - 2);
    assert!(out.stdout.chunks(2).all(|c| c == b"y\n"));
    assert!(out.stderr.contains("output limited"), "{}", out.stderr);
}

#[test]
fn collected_pipeline_refuses_an_endless_intermediate_stream() {
    let stages =
        crate::pipeline::parse("yes | head -3", std::path::Path::new("."), false).expect("parse");
    let out = crate::pipeline::run_pipeline(&stages, None, std::path::Path::new("."));
    assert!(!out.is_benign());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains("yes"));
}

#[test]
fn repeats_its_arguments() {
    let out = crate::run(
        "yes",
        &["a".into(), "b".into()],
        None,
        std::path::Path::new("."),
    );
    assert!(out.stdout.starts_with(b"a b\na b\n"));
    assert_eq!(sh("yes", &["-n"], None).1, 2);
    assert!(ok("yes", &["--", "-x"], "").starts_with("-x\n-x\n"));
}

/// A reader that takes `limit` bytes and then closes, like `head`.
struct Closing {
    taken: Vec<u8>,
    limit: usize,
}

impl Write for Closing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.taken.len() >= self.limit {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.taken.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn streaming_stops_when_the_reader_closes() {
    let mut sink = Closing {
        taken: Vec::new(),
        limit: 100_000,
    };
    let out = crate::run_streaming("yes", &[], None, std::path::Path::new("."), &mut sink);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.is_empty());
    assert!(sink.taken.len() >= 100_000 && sink.taken.len() < 200_000);
    assert!(sink.taken.chunks(2).all(|c| c == b"y\n"));
}

#[test]
fn streaming_runs_other_utilities_once() {
    let mut sink = Vec::new();
    let out = crate::run_streaming(
        "echo",
        &["hi".to_string()],
        None,
        std::path::Path::new("."),
        &mut sink,
    );
    assert_eq!(sink, b"hi\n");
    assert!(out.stdout.is_empty());
    assert_eq!(out.code, 0);
}
