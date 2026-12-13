use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Mutex};

use super::{OpenOperands, with_open_files};
use crate::test_util::sh;

/// A file whose writes the test reads back.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Read for Shared {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn reading(pairs: &[(&str, &str)]) -> OpenOperands {
    pairs
        .iter()
        .map(|(name, data)| {
            let file: Box<dyn super::OpenOperand> = Box::new(Cursor::new(data.as_bytes().to_vec()));
            (name.to_string(), file)
        })
        .collect()
}

#[test]
fn operands_read_the_files_standing_for_them() {
    let files = reading(&[("/dev/fd/63", "a\nb\n"), ("/dev/fd/62", "b\nc\n")]);
    let (out, code) = with_open_files(files, || {
        sh("comm", &["-12", "/dev/fd/63", "/dev/fd/62"], None)
    });
    assert_eq!((out.as_str(), code), ("b\n", 0));
    let files = reading(&[("/dev/fd/63", "x\ny\n")]);
    let (out, _) = with_open_files(files, || sh("grep", &["y", "/dev/fd/63"], None));
    assert_eq!(out, "y\n");
    // Gone once the call returns.
    let (_, code) = sh("cat", &["/dev/fd/63"], None);
    assert_eq!(code, 1);
}

#[test]
fn tee_writes_to_the_file_standing_for_its_operand() {
    let shared = Shared::default();
    let files: OpenOperands = vec![("/dev/fd/63".to_string(), Box::new(shared.clone()))];
    let (out, code) = with_open_files(files, || sh("tee", &["/dev/fd/63"], Some("hi\n")));
    assert_eq!((out.as_str(), code), ("hi\n", 0));
    assert_eq!(*shared.0.lock().expect("lock"), b"hi\n");
}
