use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;

fn quoted(args: &[&str]) -> String {
    let mut out = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(u16::from(b' '));
        }
        quote_arg(&arg.encode_utf16().collect::<Vec<_>>(), &mut out);
    }
    String::from_utf16(&out).expect("utf16")
}

#[test]
fn quotes_like_the_c_runtime_splits() {
    assert_eq!(quoted(&["serve", "--socket"]), "serve --socket");
    assert_eq!(
        quoted(&[r"C:\Program Files\Pled\pled.exe"]),
        r#""C:\Program Files\Pled\pled.exe""#
    );
    assert_eq!(quoted(&[""]), r#""""#);
    assert_eq!(quoted(&[r"C:\a b\"]), r#""C:\a b\\""#);
    assert_eq!(quoted(&[r#"say "hi""#]), r#""say \"hi\"""#);
    assert_eq!(quoted(&[r#"a\"b c"#]), r#""a\\\"b c""#);
    assert_eq!(quoted(&[r"C:\no\spaces"]), r"C:\no\spaces");
}

fn system32(program: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    PathBuf::from(root).join("System32").join(program)
}

#[test]
fn the_child_does_not_inherit_our_other_handles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = File::create(dir.path().join("out.log")).expect("log");
    let (mut reader, writer) = std::io::pipe().expect("pipe");
    // An inheritable handle like the ones a client gets from an ssh session.
    // SAFETY: our own pipe handle; only its inherit flag changes.
    let set = unsafe {
        SetHandleInformation(
            writer.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    };
    assert_ne!(set, 0);
    // Runs about 3 s, past the read below.
    spawn(
        &system32("PING.EXE"),
        &[OsStr::new("-n"), OsStr::new("4"), OsStr::new("127.0.0.1")],
        None,
        &log,
        &log,
    )
    .expect("spawn");
    drop(writer);
    let start = Instant::now();
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).expect("read");
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "the child held our pipe open"
    );
}

#[test]
fn passes_arguments_environment_and_stdout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("out.log");
    let log = File::create(&path).expect("log");
    spawn(
        &system32("cmd.exe"),
        &[OsStr::new("/c"), OsStr::new("echo %PLED_SPAWN_TEST%")],
        Some(("PLED_SPAWN_TEST", OsStr::new("hello world"))),
        &log,
        &log,
    )
    .expect("spawn");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.contains("hello world") {
            break;
        }
        assert!(Instant::now() < deadline, "child output: {text:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
