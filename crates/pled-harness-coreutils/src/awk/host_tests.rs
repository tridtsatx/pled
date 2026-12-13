//! Commands through a [`Host`]: what runs when, and in which order output reaches the host.

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::{Host, Spawned, with_host};
use crate::test_util::run_in;

type Log = Arc<Mutex<Vec<String>>>;

/// A host whose commands are `exit N` (status N, no output), `echo TEXT`/`lines` (output) and
/// anything else (accepts input, status 0). Every event goes to one log, in order.
struct Fake(Log);

fn status_of(command: &str) -> i32 {
    command
        .strip_prefix("exit ")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Logs what was written to a command when its input ends.
struct Input {
    command: String,
    data: Vec<u8>,
    log: Log,
}

impl Write for Input {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.data.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let text = String::from_utf8_lossy(&self.data).replace('\n', "|");
        self.log
            .lock()
            .unwrap()
            .push(format!("pipe[{}]:{text}", self.command));
    }
}

impl Host for Fake {
    fn write_stdout(&self, bytes: &[u8]) -> std::io::Result<()> {
        let text = String::from_utf8_lossy(bytes).replace('\n', "|");
        self.0.lock().unwrap().push(format!("out:{text}"));
        Ok(())
    }

    fn write_stderr(&self, bytes: &[u8]) -> std::io::Result<()> {
        let text = String::from_utf8_lossy(bytes).replace('\n', "|");
        self.0.lock().unwrap().push(format!("err:{text}"));
        Ok(())
    }

    fn run(&self, command: &str) -> std::io::Result<i32> {
        self.0.lock().unwrap().push(format!("run:{command}"));
        Ok(status_of(command))
    }

    fn spawn_writer(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Write + Send>>> {
        let code = status_of(command);
        let input = Input {
            command: command.to_string(),
            data: Vec::new(),
            log: Arc::clone(&self.0),
        };
        Ok(Spawned {
            stream: Box::new(input),
            wait: Box::new(move || code),
        })
    }

    fn spawn_reader(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Read + Send>>> {
        let code = status_of(command);
        let output = match command {
            "lines" => "l1\nl2\n".to_string(),
            other => other
                .strip_prefix("echo ")
                .map(|text| format!("{text}\n"))
                .unwrap_or_default(),
        };
        self.0.lock().unwrap().push(format!("start:{command}"));
        Ok(Spawned {
            stream: Box::new(Cursor::new(output.into_bytes())),
            wait: Box::new(move || code),
        })
    }
}

/// Runs awk with the fake host: its exit code and the host's log.
fn hosted(program: &str, stdin: &str) -> (i32, String, Vec<String>) {
    let log = Log::default();
    let host: Arc<dyn Host> = Arc::new(Fake(Arc::clone(&log)));
    let out = with_host(host, || {
        run_in(Path::new("."), "awk", &[program], Some(stdin))
    });
    assert!(out.stdout.is_empty(), "stdout goes to the host: {out:?}");
    let log = log.lock().unwrap().clone();
    (out.code, out.stderr, log)
}

fn log_of(program: &str) -> Vec<String> {
    let (code, stderr, log) = hosted(program, "");
    assert_eq!(code, 0, "{program}: {stderr}");
    log
}

#[test]
fn system_flushes_output_first_and_returns_the_status() {
    assert_eq!(
        log_of("BEGIN{print \"a\"; r = system(\"exit 3\"); print r}"),
        ["out:a|", "run:exit 3", "out:3|"]
    );
}

#[test]
fn a_new_pipe_flushes_output_and_closing_pipes_precede_the_held_back_output() {
    // gawk: `print "b" | "cat"; print "a"` shows b, then a.
    assert_eq!(
        log_of("BEGIN{print \"x\"; print \"b\" | \"cat\"; print \"a\"}"),
        ["out:x|", "pipe[cat]:b|", "out:a|"]
    );
}

#[test]
fn close_flushes_output_then_ends_the_command() {
    assert_eq!(
        log_of(
            "BEGIN{print \"a\"; print \"b\" | \"cat\"; print \"c\"; close(\"cat\"); print \"d\"}"
        ),
        ["out:a|", "out:c|", "pipe[cat]:b|", "out:d|"]
    );
}

#[test]
fn a_closed_command_starts_again_and_one_command_serves_all_prints() {
    assert_eq!(
        log_of("BEGIN{print 1 | \"cat\"; print 2 | \"cat\"; close(\"cat\"); print 3 | \"cat\"}"),
        ["pipe[cat]:1|2|", "pipe[cat]:3|"]
    );
}

#[test]
fn commands_close_last_opened_first_at_exit() {
    assert_eq!(
        log_of("BEGIN{print \"a\" | \"one\"; print \"b\" | \"two\"; print \"c\" | \"one\"}"),
        ["pipe[two]:b|", "pipe[one]:a|c|"]
    );
}

#[test]
fn close_returns_the_exit_status() {
    assert_eq!(
        log_of(
            "BEGIN{print \"x\" | \"exit 3\"; print close(\"exit 3\"); \"exit 4\" | getline; \
             print close(\"exit 4\"); print close(\"nothing\")}"
        ),
        ["pipe[exit 3]:x|", "start:exit 4", "out:3|", "out:4|-1|"]
    );
}

#[test]
fn fflush_hands_everything_over_and_names_one_output() {
    assert_eq!(
        log_of("BEGIN{print \"a\"; print \"b\" | \"cat\"; print \"c\"; print fflush()}"),
        ["out:a|", "out:c|", "pipe[cat]:b|", "out:0|"]
    );
    let (code, _, log) = hosted(
        "BEGIN{print fflush(\"nothing\"); print fflush(\"/dev/stdout\")}",
        "",
    );
    assert_eq!(code, 0);
    assert_eq!(log, ["out:-1|", "out:0|"]);
}

#[test]
fn stderr_goes_through_at_once() {
    assert_eq!(
        log_of("BEGIN{print \"a\"; print \"e\" > \"/dev/stderr\"; print \"b\"}"),
        ["err:e|", "out:a|b|"]
    );
}

#[test]
fn getline_from_a_command_reads_records_and_keeps_nr() {
    assert_eq!(
        log_of(
            "BEGIN{while ((\"lines\" | getline l) > 0) n++; print n, l, NR; \
             \"echo a b\" | getline; print NF, $2, NR; print (\"echo\" | getline x) }"
        ),
        [
            "start:lines",
            "start:echo a b",
            "start:echo",
            "out:2 l2 0|2 b 0|0|"
        ]
    );
}

#[test]
fn getline_from_a_command_in_the_main_loop_leaves_the_record_count() {
    let (code, _, log) = hosted("{ \"echo X\" $1 | getline v; print $1, v, NR }", "a\nb\n");
    assert_eq!(code, 0);
    assert_eq!(
        log,
        ["start:echo Xa", "start:echo Xb", "out:a Xa 1|b Xb 2|"]
    );
}

#[test]
fn a_broken_output_stops_the_run_quietly() {
    struct Closed;
    impl Host for Closed {
        fn write_stdout(&self, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn write_stderr(&self, _: &[u8]) -> std::io::Result<()> {
            Ok(())
        }
        fn run(&self, _: &str) -> std::io::Result<i32> {
            Ok(0)
        }
        fn spawn_writer(&self, _: &str) -> std::io::Result<Spawned<Box<dyn Write + Send>>> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn spawn_reader(&self, _: &str) -> std::io::Result<Spawned<Box<dyn Read + Send>>> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    let out = with_host(Arc::new(Closed), || {
        run_in(
            Path::new("."),
            "awk",
            &["BEGIN{while (1) { print \"y\"; system(\"\") }}"],
            None,
        )
    });
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

#[test]
fn the_output_limit_counts_what_was_handed_over() {
    let (code, stderr, _) = hosted(
        "BEGIN{while (1) { print \"xxxxxxxxxx\"; if (++n % 1000 == 0) system(\"\") }}",
        "",
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("output limit"), "{stderr}");
}
