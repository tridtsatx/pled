use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_types::{ProgressSource, TaskId, TaskProgress, TaskStatus, now_ms};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::activity::{Delta, WorkSampler, format_rate, is_stalled};
use crate::admission::SlotPermit;
use crate::lines::ParseLines;
use crate::manager::TaskEvent;
use crate::redact::StreamRedactor;
use crate::state::SharedState;
use crate::tree::{ProcessTree, Signal};

/// Minimum spacing between two `Progress` broadcasts for one task (F6). The stored
/// progress is always current; only the broadcast is thinned. A trailing emit fires
/// when output stops inside the window, and `Ended` carries the final state anyway.
pub(crate) const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(500);

/// Per-task gate for `TaskEvent::Progress` broadcasts.
#[derive(Debug)]
pub(crate) struct ProgressThrottle {
    interval: Duration,
    last_emit: Option<Instant>,
    pending: bool,
}

impl ProgressThrottle {
    pub(crate) fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_emit: None,
            pending: false,
        }
    }

    /// Called on each new progress value. Returns true when it should be broadcast now.
    pub(crate) fn on_progress(&mut self, now: Instant) -> bool {
        match self.last_emit {
            Some(prev) if now.saturating_duration_since(prev) < self.interval => {
                self.pending = true;
                false
            }
            _ => {
                self.last_emit = Some(now);
                self.pending = false;
                true
            }
        }
    }

    /// When a trailing emit is owed, the instant it becomes due.
    pub(crate) fn flush_deadline(&self) -> Option<Instant> {
        if self.pending {
            self.last_emit.map(|t| t + self.interval)
        } else {
            None
        }
    }

    /// Called when the trailing deadline fires. Returns true when an emit is owed.
    pub(crate) fn on_flush(&mut self, now: Instant) -> bool {
        if !self.pending {
            return false;
        }
        self.pending = false;
        self.last_emit = Some(now);
        true
    }

    /// Record an emit made outside the gate (a forced or final one).
    fn mark_emitted(&mut self, now: Instant) {
        self.pending = false;
        self.last_emit = Some(now);
    }
}

/// Minimum spacing between two `Output` broadcasts for one task (F6). One event per
/// read chunk (8 KiB at most) lags the event channel at a hundred concurrent builds;
/// the text in between is held and sent together, never dropped.
pub(crate) const OUTPUT_EMIT_INTERVAL: Duration = Duration::from_millis(200);
/// Held live text at or beyond this size is sent at once, whatever the interval, so a
/// fast producer holds about this much per task in RAM.
pub(crate) const OUTPUT_EMIT_MAX_BYTES: usize = 16 * 1024;

/// Per-task coalescing of `TaskEvent::Output` text: the first batch goes out at once,
/// later ones at most every [`OUTPUT_EMIT_INTERVAL`], with a trailing flush when output
/// stops inside the window and a final one before `Ended`.
#[derive(Debug)]
pub(crate) struct OutputCoalescer {
    gate: ProgressThrottle,
    held: String,
    max_bytes: usize,
}

impl OutputCoalescer {
    pub(crate) fn new(interval: Duration, max_bytes: usize) -> Self {
        Self {
            gate: ProgressThrottle::new(interval),
            held: String::new(),
            max_bytes,
        }
    }

    /// Add completed lines; returns the text to broadcast now, if any.
    pub(crate) fn push(&mut self, text: &str, now: Instant) -> Option<String> {
        if text.is_empty() {
            return None;
        }
        self.held.push_str(text);
        if self.gate.on_progress(now) {
            return Some(std::mem::take(&mut self.held));
        }
        if self.held.len() >= self.max_bytes {
            self.gate.mark_emitted(now);
            return Some(std::mem::take(&mut self.held));
        }
        None
    }

    /// When held text is owed a trailing emit, the instant it becomes due.
    pub(crate) fn flush_deadline(&self) -> Option<Instant> {
        if self.held.is_empty() {
            None
        } else {
            self.gate.flush_deadline()
        }
    }

    /// Called when the trailing deadline fires; returns the held text when it is due.
    pub(crate) fn on_flush(&mut self, now: Instant) -> Option<String> {
        if self.gate.on_flush(now) && !self.held.is_empty() {
            return Some(std::mem::take(&mut self.held));
        }
        None
    }

    /// Everything still held (the task is ending).
    pub(crate) fn take_rest(&mut self) -> Option<String> {
        if self.held.is_empty() {
            return None;
        }
        self.gate.mark_emitted(Instant::now());
        Some(std::mem::take(&mut self.held))
    }

    /// Discard held live text (no subscriber is listening).
    pub(crate) fn clear(&mut self) {
        if !self.held.is_empty() {
            self.held.clear();
            self.held.shrink_to_fit();
        }
    }
}

/// Broadcast live output text of a task, if it still exists.
fn emit_output(id: &TaskId, state: &Arc<SharedState>, text: String) {
    if state.events.receiver_count() == 0 {
        return;
    }
    let entry = state
        .tasks
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .map(|entry| (entry.info.clone(), entry.call.clone()));
    if let Some((info, call)) = entry {
        let _ = state.events.send(TaskEvent::Output { info, call, text });
    }
}

/// Broadcast the current progress snapshot of a task, if it still exists.
fn emit_progress_snapshot(id: &TaskId, state: &Arc<SharedState>) {
    let info = {
        let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        tasks.get(id).map(|e| e.info.clone())
    };
    if let Some(info) = info {
        let _ = state.events.send(TaskEvent::Progress(info));
    }
}

/// The stall tick: decide whether the task is stalled (silent for a window and
/// its tree did no work in it, see [`crate::activity`]) and, for a task whose
/// output carries no progress, show what its tree moved as the progress.
fn on_stall_tick(id: &TaskId, state: &Arc<SharedState>, window: Duration, delta: Option<Delta>) {
    let (stalled, progressed) = {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = tasks.get_mut(id) else {
            return;
        };
        if entry.info.status != TaskStatus::Running {
            return;
        }
        let mut stalled = None;
        if is_stalled(entry.last_activity.elapsed(), window, delta.as_ref()) {
            if !entry.stalled {
                entry.stalled = true;
                stalled = Some(entry.info.clone());
            }
        } else if delta.as_ref().is_some_and(Delta::is_alive) {
            // It works or waits for connections without printing: a later
            // silence is a new stall.
            entry.stalled = false;
        }
        let measured = delta.as_ref().map(|d| d.throughput().map(format_rate));
        let progressed = measured.and_then(|rate| {
            if !apply_measured(&mut entry.info.progress, rate, now_ms()) {
                return None;
            }
            entry.version_tx.send_modify(|version| *version += 1);
            Some(entry.info.clone())
        });
        (stalled, progressed)
    };
    if let Some(info) = stalled {
        let _ = state.events.send(TaskEvent::Stalled(info));
    }
    if let Some(info) = progressed {
        let _ = state.events.send(TaskEvent::Progress(info));
    }
}

/// Put the measured rate (`None`: too slow to show) into `progress`, only where
/// no other source speaks: parsed or reported progress is never replaced, and a
/// measured one is dropped once the rate fades. True when `progress` changed.
fn apply_measured(progress: &mut Option<TaskProgress>, rate: Option<String>, now: u64) -> bool {
    match (progress.as_ref().map(|p| p.source), rate) {
        (None | Some(ProgressSource::Measured), Some(message)) => {
            if progress
                .as_ref()
                .is_some_and(|p| p.message.as_ref() == Some(&message))
            {
                return false;
            }
            *progress = Some(TaskProgress {
                current: None,
                total: None,
                percent: None,
                message: Some(message),
                source: ProgressSource::Measured,
                updated_at_ms: now,
            });
            true
        }
        (Some(ProgressSource::Measured), None) => {
            *progress = None;
            true
        }
        (None | Some(ProgressSource::Reported | ProgressSource::Parsed), _) => false,
    }
}

/// How long the pipes may stay open after the root exits. On a kill the whole
/// tree is SIGKILLed first, so EOF follows at once unless a process outside the
/// tree holds a copy of the pipe (only possible without a task cgroup); output
/// still in the pipe is read, never cut, and a leaked descriptor cannot hold the
/// task past this bound.
///
/// A kill that arrives during this drain after the root exited on its own
/// finds no tree to walk: without a task cgroup, a process that escaped the
/// group before the exit (and holds the pipe) is out of reach and the task ends
/// when the bound runs out; with one, `cgroup.kill` still ends it.
pub(crate) const DRAIN_GRACE: Duration = Duration::from_secs(3);

pub(crate) fn terminal_status(
    kill_requested: bool,
    wait_failed: bool,
    exit_code: Option<i32>,
) -> TaskStatus {
    if kill_requested {
        return TaskStatus::Killed;
    }
    if wait_failed {
        return TaskStatus::Failed;
    }
    match exit_code {
        Some(0) => TaskStatus::Completed,
        Some(_) | None => TaskStatus::Failed,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_supervisor(
    id: TaskId,
    mut child: tokio::process::Child,
    tree: Arc<ProcessTree>,
    mut spool_file: tokio::fs::File,
    timeout: Option<Duration>,
    mut kill_rx: tokio::sync::watch::Receiver<bool>,
    state: Arc<SharedState>,
    permit: SlotPermit,
) {
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let exec_cfg = state.exec_config();
    let kill_grace = Duration::from_secs(exec_cfg.kill_grace_secs);
    let mut kill_requested = *kill_rx.borrow_and_update();
    let mut kill_deadline: Option<tokio::time::Instant> = None;
    if kill_requested {
        arm_kill(&tree, kill_grace, &mut kill_deadline);
    }
    let mut timed_out = false;
    // The root's exit is seen before its reap where possible, so its process
    // group is signalled while the group id cannot be recycled (`tree.rs`).
    let mut exit_watch = tree.exit_watch();
    let mut root_exited = false;

    let mut stdout_buf = [0u8; 8192];
    let mut stderr_buf = [0u8; 8192];
    let mut stdout_done = stdout.is_none();
    let mut stderr_done = stderr.is_none();
    let mut stdout_line_acc = Vec::new();
    let mut stderr_line_acc = Vec::new();
    // What the progress parser reads: lines end at `\r` too.
    let mut stdout_parse = ParseLines::default();
    let mut stderr_parse = ParseLines::default();
    // Known secrets are cut out here, before the spool, the buffer and the
    // live tail see a byte; one per stream, so a value split between two reads
    // is still whole when it is matched.
    let mut stdout_redact = StreamRedactor::default();
    let mut stderr_redact = StreamRedactor::default();

    let mut spool_written = 0u64;
    let mut spool_truncated = false;
    let max_spool_bytes = exec_cfg.max_spool_bytes;

    let stall_secs = exec_cfg.stall_secs.max(1);
    let stall_dur = Duration::from_secs(stall_secs);
    let mut stall_interval = tokio::time::interval(stall_dur);
    stall_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    stall_interval.tick().await;
    // The baseline the first stall tick measures the tree's work against.
    let mut sampler = WorkSampler::default();
    sampler.prime(&tree);

    let timeout_dur = timeout.unwrap_or(Duration::from_secs(365 * 24 * 3600));
    let timeout_sleep = tokio::time::sleep(timeout_dur);
    tokio::pin!(timeout_sleep);
    let mut timeout_active = timeout.is_some();

    let mut child_waited = false;
    let mut child_status: Option<ExitStatus> = None;
    let mut wait_failed = false;
    let mut drain_deadline: Option<tokio::time::Instant> = None;
    let mut progress_throttle = ProgressThrottle::new(PROGRESS_EMIT_INTERVAL);
    let mut output = OutputCoalescer::new(OUTPUT_EMIT_INTERVAL, OUTPUT_EMIT_MAX_BYTES);

    loop {
        if stdout_done && stderr_done && child_waited {
            break;
        }

        let flush_at = match (progress_throttle.flush_deadline(), output.flush_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
        .map(tokio::time::Instant::from_std);
        tokio::select! {
            _ = async {
                match flush_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            }, if flush_at.is_some() => {
                let now = Instant::now();
                if progress_throttle.flush_deadline().is_some_and(|at| at <= now)
                    && progress_throttle.on_flush(now)
                {
                    emit_progress_snapshot(&id, &state);
                }
                if output.flush_deadline().is_some_and(|at| at <= now)
                    && let Some(text) = output.on_flush(now)
                {
                    emit_output(&id, &state, text);
                }
            }

            res = async {
                match stdout.as_mut() {
                    Some(r) => r.read(&mut stdout_buf).await,
                    None => std::future::pending().await,
                }
            }, if !stdout_done => {
                match res {
                    Ok(0) | Err(_) => {
                        stdout_done = true;
                    }
                    Ok(n) => {
                        let chunk = stdout_redact.push(&state.redactor.current(), &stdout_buf[..n]);
                        handle_chunk(
                            &id,
                            &chunk,
                            &mut spool_file,
                            &mut spool_written,
                            &mut spool_truncated,
                            max_spool_bytes,
                            &mut stdout_line_acc,
                            &mut stdout_parse,
                            &state,
                            &mut progress_throttle,
                            &mut output,
                        ).await;
                    }
                }
            }

            res = async {
                match stderr.as_mut() {
                    Some(r) => r.read(&mut stderr_buf).await,
                    None => std::future::pending().await,
                }
            }, if !stderr_done => {
                match res {
                    Ok(0) | Err(_) => {
                        stderr_done = true;
                    }
                    Ok(n) => {
                        let chunk = stderr_redact.push(&state.redactor.current(), &stderr_buf[..n]);
                        handle_chunk(
                            &id,
                            &chunk,
                            &mut spool_file,
                            &mut spool_written,
                            &mut spool_truncated,
                            max_spool_bytes,
                            &mut stderr_line_acc,
                            &mut stderr_parse,
                            &state,
                            &mut progress_throttle,
                            &mut output,
                        ).await;
                    }
                }
            }

            _ = kill_rx.changed(), if !kill_requested => {
                kill_requested = true;
                arm_kill(&tree, kill_grace, &mut kill_deadline);
            }

            _ = wait_for_deadline(kill_deadline), if kill_deadline.is_some() => {
                tree.signal_tree(Signal::Kill);
                kill_deadline = None;
            }

            _ = wait_for_deadline(drain_deadline) => {
                break;
            }

            _ = stall_interval.tick() => {
                let delta = sampler.sample(&tree, Instant::now());
                on_stall_tick(&id, &state, stall_dur, delta);
            }

            _ = &mut timeout_sleep, if timeout_active => {
                timeout_active = false;
                timed_out = true;
                kill_deadline = None;
                tree.signal_tree(Signal::Kill);
            }

            watched = async {
                match exit_watch.as_ref() {
                    Some(watch) => watch.exited().await,
                    None => std::future::pending().await,
                }
            }, if exit_watch.is_some() => {
                exit_watch = None;
                if watched.is_ok() {
                    root_exited = true;
                    // A zombie until the reap below: its group id is still ours.
                    end_processes(&tree, timed_out || was_killed(&id, &state));
                    tree.release_group();
                }
            }

            wait_res = child.wait(), if !child_waited && exit_watch.is_none() => {
                child_waited = true;
                match wait_res {
                    Ok(status) => child_status = Some(status),
                    Err(_) => wait_failed = true,
                }
                drain_deadline = Some(tokio::time::Instant::now() + DRAIN_GRACE);
                if !root_exited {
                    // Unwatched (no pidfd, or not Linux): the old order, right
                    // after the reap; only a pid wraparound in between could
                    // hand the group id to someone else.
                    end_processes(&tree, timed_out || was_killed(&id, &state));
                    tree.release_group();
                }
            }
        }
    }

    if !child_waited {
        match child.wait().await {
            Ok(status) => child_status = Some(status),
            Err(_) => wait_failed = true,
        }
    }
    end_processes(&tree, timed_out || was_killed(&id, &state));

    // What each redactor held back: nothing follows it any more.
    for (held, line_acc, parse) in [
        (
            stdout_redact.finish(),
            &mut stdout_line_acc,
            &mut stdout_parse,
        ),
        (
            stderr_redact.finish(),
            &mut stderr_line_acc,
            &mut stderr_parse,
        ),
    ] {
        if !held.is_empty() {
            handle_chunk(
                &id,
                &held,
                &mut spool_file,
                &mut spool_written,
                &mut spool_truncated,
                max_spool_bytes,
                line_acc,
                parse,
                &state,
                &mut progress_throttle,
                &mut output,
            )
            .await;
        }
    }

    let guard_reason = {
        let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        tasks.get(&id).and_then(|e| e.guard_reason.clone())
    };
    if let Some(reason) = guard_reason {
        let line = format!("\n{reason}\n");
        let _ = spool_file.write_all(line.as_bytes()).await;
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(buffer) = tasks.get_mut(&id).and_then(|entry| entry.buffer.as_mut()) {
            buffer.push(line.as_bytes());
        }
    }

    let _ = spool_file.flush().await;
    drop(spool_file);

    let remaining_lines: Vec<String> = [&mut stdout_parse, &mut stderr_parse]
        .into_iter()
        .filter_map(|parse| parse.finish())
        .collect();

    // Held live output goes out before `Ended`, never dropped.
    if let Some(text) = output.take_rest() {
        emit_output(&id, &state, text);
    }

    let exit_code = child_status.and_then(|s| s.code());
    let now_timestamp = now_ms();

    state.guard.process_ended();
    // Free the process slot (F4) before the task turns terminal, so a spawn that
    // sees it ended (and a queued spawn) finds the slot free.
    drop(permit);

    let mut ended = false;
    let evicted = {
        let mut tasks = state
            .tasks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let ended_info = if let Some(entry) = tasks.get_mut(&id) {
            for line in remaining_lines {
                if let Some(p) = entry.parser.feed_line(&line, now_timestamp)
                    && entry.info.progress.as_ref().map(|progress| progress.source)
                        != Some(ProgressSource::Reported)
                {
                    entry.info.progress = Some(p);
                }
            }
            entry.info.warnings = entry.parser.warnings();
            entry.info.errors = entry.parser.errors();
            if wait_failed {
                entry.info.errors = entry.info.errors.saturating_add(1);
            }

            // A rate means nothing once the task is over.
            apply_measured(&mut entry.info.progress, None, now_timestamp);

            let status = terminal_status(entry.kill_requested, wait_failed, exit_code);
            entry.info.status = status;
            entry.info.exit_code = exit_code;
            entry.info.timed_out = timed_out;
            entry.info.ended_at_ms = Some(now_timestamp);
            if let Some(buffer) = entry.buffer.as_mut() {
                entry.info.output_bytes = buffer.total_bytes();
                // Finished: the doubling slack is dead weight for as long as the
                // entry is retained (up to MAX_TERMINAL_TASKS of them).
                buffer.shrink_to_fit();
            }
            entry.tree = None;
            entry.version_tx.send_modify(|version| *version += 1);
            Some(entry.info.clone())
        } else {
            None
        };
        // Sent under the lock (a broadcast send never blocks): whoever sees
        // the task terminal under this lock afterwards — a dropped
        // `ForegroundGuard` sending `Unreported` — is ordered after `Ended`.
        if let Some(info) = ended_info {
            ended = true;
            let _ = state.events.send(TaskEvent::Ended(info));
        }
        state.prune_terminal_overflow(&mut tasks)
    };
    drop(evicted);
    // F5: an occasional sweep of spools no task holds any more.
    if ended {
        crate::spool::on_ended(&state);
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_chunk(
    id: &TaskId,
    chunk: &[u8],
    spool_file: &mut tokio::fs::File,
    spool_written: &mut u64,
    spool_truncated: &mut bool,
    max_spool_bytes: u64,
    line_acc: &mut Vec<u8>,
    parse: &mut ParseLines,
    state: &Arc<SharedState>,
    progress_throttle: &mut ProgressThrottle,
    output: &mut OutputCoalescer,
) {
    if !*spool_truncated && !state.guard.spool_allowed() {
        let _ = spool_file
            .write_all(b"\n[spool stopped: low disk space]\n")
            .await;
        let _ = spool_file.flush().await;
        *spool_truncated = true;
    }
    if !*spool_truncated {
        if *spool_written + chunk.len() as u64 <= max_spool_bytes {
            let _ = spool_file.write_all(chunk).await;
            *spool_written += chunk.len() as u64;
        } else {
            let allow = max_spool_bytes.saturating_sub(*spool_written) as usize;
            if allow > 0 {
                let _ = spool_file.write_all(&chunk[..allow]).await;
                *spool_written += allow as u64;
            }
            let marker = format!("\n[spool truncated at {max_spool_bytes} bytes]\n");
            let _ = spool_file.write_all(marker.as_bytes()).await;
            *spool_truncated = true;
        }
        let _ = spool_file.flush().await;
    }

    line_acc.extend_from_slice(chunk);
    let mut complete_lines: Vec<String> = Vec::new();
    while let Some(pos) = line_acc.iter().position(|b| *b == b'\n') {
        let line_bytes: Vec<u8> = line_acc.drain(..=pos).collect();
        let mut slice = &line_bytes[..line_bytes.len() - 1];
        if slice.ends_with(b"\r") {
            slice = &slice[..slice.len() - 1];
        }
        complete_lines.push(String::from_utf8_lossy(slice).into_owned());
    }
    if line_acc.len() > 64 * 1024 {
        let dropped = std::mem::take(line_acc);
        complete_lines.push(String::from_utf8_lossy(&dropped).into_owned());
    }

    // The live tail, before the parser sees the lines: this is the output the
    // client draws, and the parser's job is to summarise progress out of it.
    let live_text = if complete_lines.is_empty() {
        String::new()
    } else {
        let mut text = complete_lines.join("\n");
        text.push('\n');
        text
    };

    let parse_lines = parse.push(chunk);
    let now_timestamp = now_ms();
    let mut progress_to_emit = None;
    let mut output_to_emit = None;

    {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = tasks.get_mut(id) {
            if let Some(buffer) = entry.buffer.as_mut() {
                buffer.push(chunk);
                entry.info.output_bytes = buffer.total_bytes();
            }
            entry.last_activity = std::time::Instant::now();
            entry.stalled = false;

            let mut any_progress = false;
            for line in parse_lines {
                if let Some(p) = entry.parser.feed_line(&line, now_timestamp)
                    && entry.info.progress.as_ref().map(|pr| pr.source)
                        != Some(ProgressSource::Reported)
                {
                    entry.info.progress = Some(p);
                    any_progress = true;
                }
            }
            entry.info.warnings = entry.parser.warnings();
            entry.info.errors = entry.parser.errors();

            if any_progress {
                entry.version_tx.send_modify(|v| *v += 1);
                if progress_throttle.on_progress(Instant::now()) {
                    progress_to_emit = Some(entry.info.clone());
                }
            }
            if state.events.receiver_count() > 0 {
                if let Some(text) = output.push(&live_text, Instant::now()) {
                    output_to_emit = Some((entry.info.clone(), entry.call.clone(), text));
                }
            } else {
                output.clear();
            }
        }
    }

    if let Some(info) = progress_to_emit {
        let _ = state.events.send(TaskEvent::Progress(info));
    }
    if let Some((info, call, text)) = output_to_emit {
        let _ = state.events.send(TaskEvent::Output { info, call, text });
    }
}

async fn wait_for_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

fn arm_kill(tree: &ProcessTree, grace: Duration, deadline: &mut Option<tokio::time::Instant>) {
    if grace.is_zero() {
        tree.signal_tree(Signal::Kill);
    } else {
        tree.signal_tree(Signal::Terminate);
        *deadline = Some(tokio::time::Instant::now() + grace);
    }
}

/// Whoever stopped the task: a kill request, an abandoned foreground read, the
/// resource guard (all set `kill_requested` on the entry).
fn was_killed(id: &TaskId, state: &SharedState) -> bool {
    let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
    tasks.get(id).is_some_and(|entry| entry.kill_requested)
}

/// The root is gone. A killed (or timed out) task takes its whole tree with
/// it; one that exited on its own takes its process group — the background
/// jobs it left — but not what it deliberately detached.
fn end_processes(tree: &ProcessTree, killed: bool) {
    if killed {
        tree.signal_tree(Signal::Kill);
    } else {
        tree.signal_group(Signal::Kill);
    }
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod supervisor_tests;
