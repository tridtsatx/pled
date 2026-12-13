//! What a running task is doing besides printing: CPU time and bytes moved by
//! its process tree, and whether it holds a listening socket. A task that
//! prints nothing is not stalled while it burns CPU or moves bytes (`scp`
//! prints no progress without a TTY), nor while it waits for connections (an
//! `http.server` is meant to be quiet); the bytes per second are the progress
//! of a task whose output has none.
//!
//! Sampled only on the supervisor's stall tick: no timer of its own. Linux
//! reads `/proc/<pid>/stat` (utime + stime) and `/proc/<pid>/io` (rchar/wchar,
//! which count socket traffic too) of every process of the tree, and matches
//! the sockets in their `fd` directories against the LISTEN rows of
//! `/proc/net/tcp{,6}`. Windows reads `GetProcessTimes` and
//! `GetProcessIoCounters` (all I/O, pipes and sockets included) of every
//! process in the task's Job Object, and sees no listening socket. Elsewhere
//! there is no sample and the stall decision falls back to output alone.
//!
//! The state is one entry per live process of one task, replaced whole on each
//! sample, so it is capped by the tree walk's own bound.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::tree::ProcessTree;

/// CPU time over a window, in per mille of one core, that counts as work: a
/// hung process burns none, an idle shell loop next to nothing.
const MIN_CPU_PERMILLE: u64 = 10;
/// Bytes read or written over a window that count as work.
const MIN_IO_BYTES: u64 = 64 * 1024;
/// Below this rate there is no throughput to show: a dev server's trickle is
/// not a transfer.
const MIN_RATE_BPS: u64 = 64 * 1024;

/// Counters of one process, since its start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    pub(crate) cpu_ms: u64,
    pub(crate) read: u64,
    pub(crate) written: u64,
}

/// A process by identity: a reused pid has a different start time.
type Key = (u32, u64);

/// Work done by the tree between two samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Delta {
    /// CPU time of every process, summed.
    pub(crate) cpu_ms: u64,
    /// Bytes moved by the busiest process (the larger of its read and written
    /// bytes). A pipeline hands the same bytes from one process to the next, so
    /// summing would count one transfer once per stage.
    pub(crate) io_bytes: u64,
    pub(crate) elapsed: Duration,
    /// Some process of the tree holds a listening TCP socket.
    pub(crate) listening: bool,
}

impl Delta {
    /// Whether the tree did anything worth calling work over `elapsed`.
    pub(crate) fn is_work(&self) -> bool {
        let window_ms = self.elapsed.as_millis().min(u128::from(u64::MAX)) as u64;
        self.cpu_ms.saturating_mul(1000) >= window_ms.saturating_mul(MIN_CPU_PERMILLE)
            || self.io_bytes >= MIN_IO_BYTES
    }

    /// Reason enough for a silent task not to be called stalled: it works, or
    /// it waits for connections.
    pub(crate) fn is_alive(&self) -> bool {
        self.listening || self.is_work()
    }

    /// Bytes per second, when high enough to be worth showing.
    pub(crate) fn throughput(&self) -> Option<u64> {
        let secs = self.elapsed.as_secs_f64();
        if secs <= 0.0 {
            return None;
        }
        let rate = (self.io_bytes as f64 / secs) as u64;
        (rate >= MIN_RATE_BPS).then_some(rate)
    }
}

/// The stall decision: silent for a whole window, no work in it and no
/// listening socket. Without a sample (`delta` is `None`) only the silence
/// counts.
pub(crate) fn is_stalled(since_output: Duration, window: Duration, delta: Option<&Delta>) -> bool {
    since_output >= window && !delta.is_some_and(Delta::is_alive)
}

/// `≈ 42 MB/s`: three significant digits at most, binary units.
pub(crate) fn format_rate(bytes_per_sec: u64) -> String {
    const UNITS: [&str; 4] = ["B/s", "KB/s", "MB/s", "GB/s"];
    let mut value = bytes_per_sec as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 && unit > 0 {
        format!("≈ {value:.1} {}", UNITS[unit])
    } else {
        format!("≈ {value:.0} {}", UNITS[unit])
    }
}

/// Counter deltas between two samples of one task. A process new since the
/// last sample counts in full (its counters began at its start); one that is
/// gone takes its counters with it.
fn diff(
    prev: &HashMap<Key, Counters>,
    now: &[(Key, Counters)],
    elapsed: Duration,
    listening: bool,
) -> Delta {
    let mut cpu_ms = 0u64;
    let mut io_bytes = 0u64;
    for (key, counters) in now {
        let before = prev.get(key).copied().unwrap_or_default();
        cpu_ms = cpu_ms.saturating_add(counters.cpu_ms.saturating_sub(before.cpu_ms));
        let read = counters.read.saturating_sub(before.read);
        let written = counters.written.saturating_sub(before.written);
        io_bytes = io_bytes.max(read.max(written));
    }
    Delta {
        cpu_ms,
        io_bytes,
        elapsed,
        listening,
    }
}

/// Per-task sampler, owned by its supervisor.
#[derive(Debug, Default)]
pub(crate) struct WorkSampler {
    prev: HashMap<Key, Counters>,
    at: Option<Instant>,
}

impl WorkSampler {
    /// Take the first sample, the baseline the next one is measured against.
    pub(crate) fn prime(&mut self, tree: &ProcessTree) {
        self.sample(tree, Instant::now());
    }

    /// Work since the previous sample; `None` when there is no previous one or
    /// this platform cannot be sampled.
    pub(crate) fn sample(&mut self, tree: &ProcessTree, now: Instant) -> Option<Delta> {
        let counters = read_tree(tree);
        let delta = match (self.at, counters.is_empty()) {
            (Some(at), false) => Some(diff(
                &self.prev,
                &counters,
                now.saturating_duration_since(at),
                holds_listener(&counters),
            )),
            _ => None,
        };
        if !counters.is_empty() {
            self.prev = counters.iter().copied().collect();
            self.at = Some(now);
        }
        delta
    }
}

#[cfg(target_os = "linux")]
fn read_tree(tree: &ProcessTree) -> Vec<(Key, Counters)> {
    let ticks = clock_ticks_per_sec();
    tree.live_members()
        .into_iter()
        .filter_map(|(pid, start)| Some(((pid, start), read_process(pid, ticks)?)))
        .collect()
}

/// Every process of the task's job, by (pid, creation time).
#[cfg(windows)]
fn read_tree(tree: &ProcessTree) -> Vec<(Key, Counters)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetProcessIoCounters, GetProcessTimes, IO_COUNTERS,
    };

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }
    let Some(job) = tree.job() else {
        return Vec::new();
    };
    job.members(0)
        .into_iter()
        .filter_map(|(pid, process)| {
            let raw = std::os::windows::io::AsRawHandle::as_raw_handle(&process);
            let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: a valid process handle and four writable FILETIMEs.
            let ok =
                unsafe { GetProcessTimes(raw, &mut created, &mut exited, &mut kernel, &mut user) };
            if ok == 0 {
                return None;
            }
            let mut io = IO_COUNTERS::default();
            // SAFETY: a valid process handle and a writable IO_COUNTERS. On
            // failure the counters stay zero and the CPU time still counts.
            unsafe { GetProcessIoCounters(raw, &mut io) };
            let counters = Counters {
                // FILETIME counts 100 ns.
                cpu_ms: ticks(kernel).saturating_add(ticks(user)) / 10_000,
                read: io.ReadTransferCount,
                written: io.WriteTransferCount,
            };
            Some(((pid, ticks(created)), counters))
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn read_tree(_tree: &ProcessTree) -> Vec<(Key, Counters)> {
    Vec::new()
}

/// Whether any of the processes holds a listening TCP socket.
#[cfg(target_os = "linux")]
fn holds_listener(counters: &[(Key, Counters)]) -> bool {
    // ponytail: the sockets table is the first process's network namespace; a
    // descendant that unshared its own is not seen. Read each member's table
    // if that ever matters.
    let Some(((first, _), _)) = counters.first() else {
        return false;
    };
    let listening: std::collections::HashSet<u64> = ["tcp", "tcp6"]
        .into_iter()
        .filter_map(|table| std::fs::read_to_string(format!("/proc/{first}/net/{table}")).ok())
        .flat_map(|text| listening_inodes(&text))
        .collect();
    if listening.is_empty() {
        return false;
    }
    counters.iter().any(|((pid, _), _)| {
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return false;
        };
        fds.flatten()
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .filter_map(|link| socket_inode(&link.to_string_lossy()))
            .any(|inode| listening.contains(&inode))
    })
}

#[cfg(not(target_os = "linux"))]
fn holds_listener(_counters: &[(Key, Counters)]) -> bool {
    false
}

/// Inodes of the sockets in LISTEN state (`0A`) of a `/proc/net/tcp{,6}` table.
/// Columns: `sl local rem st tx:rx tr:when retrnsmt uid timeout inode ...`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn listening_inodes(table: &str) -> Vec<u64> {
    table
        .lines()
        .skip(1)
        .filter_map(|row| {
            let mut cols = row.split_whitespace();
            let state = cols.nth(3)?;
            let inode = cols.nth(5)?;
            (state == "0A").then(|| inode.parse().ok()).flatten()
        })
        .collect()
}

/// The inode of an `fd` link `socket:[12345]`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

#[cfg(target_os = "linux")]
fn clock_ticks_per_sec() -> u64 {
    // SAFETY: a plain query with a constant name.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(ticks).ok().filter(|t| *t > 0).unwrap_or(100)
}

/// Counters of one live process; `None` when it is gone. A process whose
/// `io` file is unreadable (another user's) still counts its CPU.
#[cfg(target_os = "linux")]
fn read_process(pid: u32, ticks: u64) -> Option<Counters> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let cpu_ticks = parse_cpu_ticks(&stat)?;
    let (read, written) = std::fs::read_to_string(format!("/proc/{pid}/io"))
        .ok()
        .and_then(|io| parse_io(&io))
        .unwrap_or_default();
    Some(Counters {
        cpu_ms: cpu_ticks.saturating_mul(1000) / ticks,
        read,
        written,
    })
}

/// `utime + stime` in clock ticks from `/proc/<pid>/stat`. The command name
/// may hold spaces and parentheses, so fields are counted after the last `)`:
/// `state` is field 3, `utime` 14, `stime` 15.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_cpu_ticks(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

/// `(rchar, wchar)` from `/proc/<pid>/io`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_io(io: &str) -> Option<(u64, u64)> {
    let field = |key: &str| {
        io.lines().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            (k == key).then(|| v.trim().parse().ok()).flatten()
        })
    };
    Some((field("rchar")?, field("wchar")?))
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod activity_tests;
