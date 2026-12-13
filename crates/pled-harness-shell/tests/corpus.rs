//! The complete applicable shell corpus, embedded and against real system bash.
//! The embedded child re-enters its parent test; no ignored helper is counted as coverage.

#[path = "corpus/support.rs"]
mod support;

use std::fs;
use std::path::Path;

use pled_harness_shell::{Streams, run_in};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/corpus"))
}

#[test]
fn corpus_embedded() {
    if let Some(script) = std::env::var_os("PLED_CORPUS_SCRIPT") {
        let out = std::env::var_os("PLED_CORPUS_OUT").expect("child output path");
        let script = script.to_str().expect("UTF-8 script");
        let cwd = std::env::current_dir().expect("cwd");
        let streams = Streams {
            // The parent already redirects stdin and stderr to null. On Windows,
            // temporary files in this cwd would be visible to find and dotglob.
            stdout: Some(
                fs::OpenOptions::new()
                    .append(true)
                    .open(out)
                    .expect("open out"),
            ),
            ..Streams::default()
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let code = runtime.block_on(run_in(script, &cwd, streams));
        runtime.shutdown_background();
        std::process::exit(code.map_or(255, i32::from));
    }
    let exe = std::env::current_exe().expect("test executable");
    support::check(root(), true, false, |case, cwd, out| {
        let mut command = support::command(&exe, cwd);
        command
            .args(["--exact", "corpus_embedded", "--test-threads=1"])
            .env("PLED_CORPUS_SCRIPT", &case.script)
            .env("PLED_CORPUS_OUT", out);
        support::run_process(command, out, false)
    });
}

/// Linux's normal test run checks the fixtures too; only `PLED_CORPUS_BLESS=1` rewrites them.
#[cfg(target_os = "linux")]
#[test]
fn corpus_system_bash() {
    let bash = match std::env::var_os("PLED_CORPUS_BASH") {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            assert!(path.is_absolute(), "PLED_CORPUS_BASH must be absolute");
            path
        }
        None => {
            let Some(path) = ["/bin/bash", "/usr/bin/bash"]
                .into_iter()
                .map(std::path::PathBuf::from)
                .find(|path| path.is_file())
            else {
                eprintln!("system bash unavailable; fixture oracle not run");
                return;
            };
            path
        }
    };
    let bless = std::env::var_os("PLED_CORPUS_BLESS").is_some_and(|value| value == "1");
    if bless {
        let args: Vec<_> = std::env::args().skip(1).collect();
        assert!(
            args.iter().any(|arg| arg == "--exact")
                && args
                    .iter()
                    .map(String::as_str)
                    .filter(|arg| !arg.starts_with('-'))
                    .eq(["corpus_system_bash"]),
            "bless requires the exact corpus_system_bash test, not a parallel corpus run"
        );
    }
    support::check(root(), false, bless, |case, cwd, out| {
        let mut command = support::command(&bash, cwd);
        std::os::unix::process::CommandExt::arg0(&mut command, "bash");
        command.args(["--noprofile", "--norc", "-c", &case.script]);
        support::run_process(command, out, true)
    });
}
