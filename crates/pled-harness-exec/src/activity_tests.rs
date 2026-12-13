use std::collections::HashMap;
use std::time::Duration;

use super::*;

const WINDOW: Duration = Duration::from_secs(120);

fn delta(cpu_ms: u64, io_bytes: u64) -> Delta {
    Delta {
        cpu_ms,
        io_bytes,
        elapsed: WINDOW,
        listening: false,
    }
}

fn listening() -> Delta {
    Delta {
        listening: true,
        ..delta(0, 0)
    }
}

#[test]
fn silent_and_idle_is_stalled() {
    assert!(is_stalled(WINDOW, WINDOW, Some(&delta(0, 0))));
    assert!(is_stalled(WINDOW, WINDOW, Some(&delta(100, 4096))));
}

#[test]
fn recent_output_is_never_stalled() {
    assert!(!is_stalled(
        Duration::from_secs(119),
        WINDOW,
        Some(&delta(0, 0))
    ));
}

#[test]
fn cpu_or_io_work_is_not_stalled() {
    // 1% of a core over 120 s is 1.2 s of CPU.
    assert!(!is_stalled(WINDOW, WINDOW, Some(&delta(1_200, 0))));
    assert!(!is_stalled(WINDOW, WINDOW, Some(&delta(0, 64 * 1024))));
    // Just under both thresholds.
    assert!(is_stalled(
        WINDOW,
        WINDOW,
        Some(&delta(1_199, 64 * 1024 - 1))
    ));
}

#[test]
fn a_listening_server_is_never_stalled() {
    assert!(!is_stalled(WINDOW, WINDOW, Some(&listening())));
    assert!(!is_stalled(WINDOW * 100, WINDOW, Some(&listening())));
    // Silent, no IO, nothing listening: that one is stalled.
    assert!(is_stalled(WINDOW, WINDOW, Some(&delta(0, 0))));
    // IO moving without a listener is alive too.
    assert!(!is_stalled(WINDOW, WINDOW, Some(&delta(0, 1 << 20))));
}

#[test]
fn without_a_sample_only_silence_counts() {
    assert!(is_stalled(WINDOW, WINDOW, None));
    assert!(!is_stalled(Duration::from_secs(5), WINDOW, None));
}

#[test]
fn throughput_has_a_floor() {
    // 42 MiB over 120 s.
    let d = delta(0, 42 * 1024 * 1024 * 120);
    assert_eq!(d.throughput(), Some(42 * 1024 * 1024));
    assert_eq!(delta(0, 1024).throughput(), None);
    let zero = Delta {
        cpu_ms: 0,
        io_bytes: 1 << 30,
        elapsed: Duration::ZERO,
        listening: false,
    };
    assert_eq!(zero.throughput(), None);
}

#[test]
fn rate_formatting() {
    assert_eq!(format_rate(512), "≈ 512 B/s");
    assert_eq!(format_rate(64 * 1024), "≈ 64 KB/s");
    assert_eq!(format_rate(1536 * 1024), "≈ 1.5 MB/s");
    assert_eq!(format_rate(42 * 1024 * 1024), "≈ 42 MB/s");
    assert_eq!(format_rate(3 * 1024 * 1024 * 1024), "≈ 3.0 GB/s");
    assert_eq!(format_rate(5000 * 1024 * 1024 * 1024), "≈ 5000 GB/s");
}

fn c(cpu_ms: u64, read: u64, written: u64) -> Counters {
    Counters {
        cpu_ms,
        read,
        written,
    }
}

#[test]
fn diff_counts_new_processes_in_full_and_takes_the_busiest_io() {
    let mut prev = HashMap::new();
    prev.insert((1, 10), c(100, 1000, 500));
    prev.insert((2, 20), c(50, 0, 0)); // gone by now
    let now = [
        ((1, 10), c(300, 1_001_000, 500)),  // scp: read 1 MB
        ((3, 30), c(10, 900_000, 900_000)), // ssh, new
    ];
    let d = diff(&prev, &now, Duration::from_secs(10), false);
    assert_eq!(d.cpu_ms, 200 + 10);
    assert_eq!(d.io_bytes, 1_000_000);
}

#[test]
fn diff_survives_counters_going_backwards() {
    let mut prev = HashMap::new();
    prev.insert((1, 10), c(500, 9_000, 9_000));
    let d = diff(
        &prev,
        &[((1, 10), c(100, 10, 10))],
        Duration::from_secs(1),
        false,
    );
    assert_eq!((d.cpu_ms, d.io_bytes), (0, 0));
}

#[test]
fn cpu_ticks_after_a_command_with_parentheses() {
    let stat = "42 (a (b) c) S 1 42 42 0 -1 4194560 100 0 0 0 7 5 0 0 20 0 1 0 12345 1 2";
    assert_eq!(parse_cpu_ticks(stat), Some(12));
    assert_eq!(parse_cpu_ticks("garbage"), None);
}

#[test]
fn io_counters() {
    let io = "rchar: 100\nwchar: 200\nsyscr: 1\nsyscw: 2\nread_bytes: 0\n";
    assert_eq!(parse_io(io), Some((100, 200)));
    assert_eq!(parse_io("syscr: 1\n"), None);
}

#[test]
fn listen_rows_of_the_tcp_table() {
    let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000000000000000 100 0 0 10 0\n\
   1: 0100007F:1F91 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 4343 1 0000000000000000 100 0 0 10 0\n\
   2: 0100007F:1F92 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4444 1 0000000000000000 100 0 0 10 0\n";
    assert_eq!(listening_inodes(table), vec![4242, 4444]);
    assert_eq!(listening_inodes(""), Vec::<u64>::new());
    assert_eq!(listening_inodes("header only\n"), Vec::<u64>::new());
}

#[test]
fn socket_links_carry_an_inode() {
    assert_eq!(socket_inode("socket:[4242]"), Some(4242));
    assert_eq!(socket_inode("pipe:[4242]"), None);
    assert_eq!(socket_inode("/dev/null"), None);
    assert_eq!(socket_inode("socket:[x]"), None);
}

/// This very process as the "task": it holds a listener, then it does not.
#[cfg(target_os = "linux")]
#[test]
fn the_sampler_sees_a_listening_socket() {
    let tree = ProcessTree::new(Some(std::process::id()), None);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let mut sampler = WorkSampler::default();
    sampler.prime(&tree);
    let held = sampler.sample(&tree, Instant::now()).expect("sample");
    assert!(held.listening, "{held:?}");
    assert!(held.is_alive());
    drop(listener);
}

#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn sampler_sees_a_busy_child_and_not_a_sleeping_one() {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    use tokio::process::Command;

    #[cfg(target_os = "linux")]
    let spawn = |script: &str| {
        let child = Command::new("sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn");
        let tree = ProcessTree::new(child.id(), None);
        (child, tree)
    };
    #[cfg(target_os = "linux")]
    let (busy_script, idle_script) = ("echo ready; while :; do :; done", "echo ready; read hold");
    // Windows: in a job, as a task runs; the job's end kills it.
    #[cfg(windows)]
    let spawn = |script: &str| {
        let mut cmd = Command::new("cmd");
        // Without /q, FOR echoes its body until the unread stdout pipe fills and parks cmd.
        cmd.raw_arg(format!("/d /q /c {script}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let (child, job) = crate::job::spawn(&mut cmd, None, false, None).expect("spawn");
        let tree = ProcessTree::new(child.id(), None).with_job(job);
        (child, tree)
    };
    #[cfg(windows)]
    let (busy_script, idle_script) = (
        "echo ready&for /l %i in (0,0,1) do rem",
        "echo ready&set /p hold=",
    );
    let (mut busy_child, busy) = spawn(busy_script);
    let (mut idle_child, idle) = spawn(idle_script);
    // Measure after shell startup. Keeping stdin open parks the idle shell.
    for child in [&mut busy_child, &mut idle_child] {
        let mut ready = [0; 5];
        tokio::time::timeout(
            Duration::from_secs(10),
            child.stdout.as_mut().unwrap().read_exact(&mut ready),
        )
        .await
        .expect("child did not signal readiness")
        .unwrap();
        assert_eq!(&ready, b"ready");
    }

    let mut busy_sampler = WorkSampler::default();
    let mut idle_sampler = WorkSampler::default();
    busy_sampler.prime(&busy);
    idle_sampler.prime(&idle);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let later = Instant::now();
    let busy_delta = busy_sampler.sample(&busy, later).expect("sample");
    let idle_delta = idle_sampler.sample(&idle, later).expect("sample");
    assert!(busy_delta.is_work(), "{busy_delta:?}");
    assert!(!idle_delta.is_work(), "{idle_delta:?}");
    assert!(
        !idle_delta.listening && !idle_delta.is_alive(),
        "{idle_delta:?}"
    );
}
