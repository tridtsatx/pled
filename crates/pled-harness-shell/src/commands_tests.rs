use std::time::Duration;

use super::{parse_timeout, ulimit};

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

#[test]
fn timeout_takes_gnu_options() {
    let call = parse_timeout(&words(&[
        "-s",
        "KILL",
        "-k5",
        "--preserve-status",
        "1.5m",
        "make",
        "-j",
    ]))
    .unwrap();
    assert_eq!(call.limit, Some(Duration::from_secs(90)));
    assert_eq!(call.signal, ("KILL", 9));
    assert_eq!(call.kill_after, Some(Duration::from_secs(5)));
    assert!(call.preserve_status);
    assert_eq!(call.command, words(&["make", "-j"]));
    assert_eq!(call.timed_out_status(), 137);

    let call = parse_timeout(&words(&["--signal=INT", "-v", "0", "x"])).unwrap();
    assert_eq!(call.limit, None);
    assert_eq!(call.signal, ("INT", 2));
    assert!(call.verbose);
    assert_eq!(call.timed_out_status(), 124);
    assert_eq!(
        parse_timeout(&words(&["-s", "9", "2", "x"]))
            .unwrap()
            .signal,
        ("KILL", 9)
    );
    assert_eq!(
        parse_timeout(&words(&["-sSIGHUP", "2", "x"]))
            .unwrap()
            .signal,
        ("HUP", 1)
    );
    assert_eq!(
        parse_timeout(&words(&["2", "-s", "x"])).unwrap().command,
        words(&["-s", "x"])
    );
}

#[test]
fn timeout_refuses_what_it_cannot_do() {
    for args in [
        &["5"][..],
        &[],
        &["-s", "BOGUS", "1", "x"],
        &["x1", "cmd"],
        &["--foreground", "1", "x"],
        &["-q", "1", "x"],
        &["-k"],
    ] {
        assert!(parse_timeout(&words(args)).is_err(), "{args:?}");
    }
}

#[test]
fn ulimit_reports_unlimited_and_refuses_real_limits() {
    assert_eq!(ulimit(&[]), ("unlimited\n".into(), String::new(), 0));
    assert_eq!(ulimit(&words(&["-n"])).0, "unlimited\n");
    assert_eq!(ulimit(&words(&["-Sn"])).0, "unlimited\n");
    let (all, _, code) = ulimit(&words(&["-a"]));
    assert_eq!(code, 0);
    assert!(
        all.contains("open files                          (-n) unlimited\n"),
        "{all}"
    );
    assert_eq!(all.lines().count(), 17);
    assert_eq!(ulimit(&words(&["-n", "unlimited"])).2, 0);
    let (_, err, code) = ulimit(&words(&["-n", "4096"]));
    assert_eq!(code, 1);
    assert_eq!(
        err,
        "ulimit: open files: cannot modify limit: not supported on Windows\n"
    );
    assert_eq!(ulimit(&words(&["-Z"])).2, 2);
    assert_eq!(ulimit(&words(&["-n", "abc"])).2, 1);
}
