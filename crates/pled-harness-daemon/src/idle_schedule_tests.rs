use super::*;

fn secs(base: Instant, s: u64) -> Instant {
    base + Duration::from_secs(s)
}

const TIMEOUT: Duration = Duration::from_secs(600);

#[test]
fn nothing_waiting_means_no_deadline() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.observe(t0, 1, false, None);
    assert_eq!(
        s.next_deadline(),
        None,
        "busy core, no eviction, no timeout"
    );
    assert_eq!(s.due(secs(t0, 10_000)), Due::default());
}

#[test]
fn trim_fires_after_the_delay_even_with_a_client_attached_and_only_once() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, Some(TIMEOUT));
    s.observe(t0, 0, false, None); // a turn is running
    let end = secs(t0, 100);
    s.observe(end, 1, true, None); // turn ended, client still attached
    assert_eq!(s.next_deadline(), Some(end + TRIM_DELAY));
    assert!(!s.due(end).trim);
    assert!(s.due(end + TRIM_DELAY).trim);
    s.trimmed();
    assert_eq!(
        s.next_deadline(),
        None,
        "attached: no shutdown clock either"
    );
    // Idle observations after the trim do not re-arm it...
    s.observe(secs(end, 50), 1, true, None);
    assert!(!s.due(secs(end, 500)).trim);
    // ...a new busy period does.
    s.observe(secs(end, 60), 1, false, None);
    s.observe(secs(end, 70), 1, true, None);
    assert_eq!(s.next_deadline(), Some(secs(end, 70) + TRIM_DELAY));
}

#[test]
fn catalog_completions_before_and_after_the_first_trim_coalesce() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    let first = secs(t0, 3);
    s.catalog_finished(first);
    assert!(!s.due(t0 + TRIM_DELAY).trim);
    assert!(s.due(first + TRIM_DELAY).trim);
    s.trimmed();
    assert_eq!(s.next_deadline(), None);

    let late = secs(t0, 60);
    s.catalog_finished(late);
    s.observe(late, 1, true, None);
    let last = secs(late, 2);
    s.catalog_finished(last);
    assert!(!s.due(late + TRIM_DELAY).trim);
    assert_eq!(s.next_deadline(), Some(last + TRIM_DELAY));
    assert!(s.due(last + TRIM_DELAY).trim);
    s.trimmed();
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn catalog_completion_never_trims_while_busy() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.observe(t0, 1, false, None);
    s.catalog_finished(secs(t0, 2));
    assert_eq!(s.next_deadline(), None);
    let end = secs(t0, 20);
    s.observe(end, 1, true, None);
    assert_eq!(s.next_deadline(), Some(end + TRIM_DELAY));
}

#[test]
fn catalog_completion_does_not_postpone_eviction_or_shutdown() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, Some(TIMEOUT));
    let evict = secs(t0, 599);
    s.observe(t0, 0, true, Some(evict));
    s.trimmed();
    s.catalog_finished(secs(t0, 598));
    assert_eq!(s.next_deadline(), Some(evict));
    s.eviction_pass_done(evict, None);
    assert_eq!(s.next_deadline(), Some(t0 + TIMEOUT));
}

#[test]
fn a_short_busy_gap_does_not_trim() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.observe(t0, 1, false, None);
    s.observe(secs(t0, 1), 1, true, None);
    s.observe(secs(t0, 3), 1, false, None); // next turn started within the delay
    assert!(!s.due(secs(t0, 10)).trim);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn idle_shutdown_needs_no_clients_and_an_idle_core() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, Some(TIMEOUT));
    assert_eq!(s.next_deadline(), Some(t0 + TRIM_DELAY), "trim comes first");
    s.trimmed();
    assert_eq!(s.next_deadline(), Some(t0 + TIMEOUT));
    assert!(!s.due(secs(t0, 599)).shutdown);
    assert!(s.due(secs(t0, 600)).shutdown);
    // A client attaches: the clock is cleared and restarts after it leaves.
    s.connection_opened();
    s.observe(secs(t0, 300), 1, true, None);
    assert_eq!(s.next_deadline(), None);
    s.observe(secs(t0, 400), 0, true, None);
    assert_eq!(s.next_deadline(), Some(secs(t0, 1000)));
    // Work starts: cleared again.
    s.observe(secs(t0, 500), 0, false, None);
    assert!(!s.due(secs(t0, 5000)).shutdown);
}

#[test]
fn remote_control_keeps_the_daemon_up_and_off_restarts_the_clock() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, Some(TIMEOUT));
    s.trimmed();
    s.set_remote_enabled(true);
    s.observe(secs(t0, 100), 0, true, None);
    assert_eq!(
        s.next_deadline(),
        None,
        "no shutdown deadline, no timer at rest"
    );
    assert!(!s.due(secs(t0, 100_000)).shutdown);
    // Switched off while idle: the full timeout counts from there.
    s.set_remote_enabled(false);
    s.observe(secs(t0, 5000), 0, true, None);
    assert_eq!(s.next_deadline(), Some(secs(t0, 5600)));
}

#[test]
fn zero_timeout_never_shuts_down() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.trimmed();
    s.observe(t0, 0, true, None);
    assert_eq!(s.next_deadline(), None);
    assert!(!s.due(secs(t0, 1_000_000)).shutdown);
}

#[test]
fn eviction_is_a_one_shot_deadline_with_a_retry_floor() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.trimmed();
    s.observe(t0, 1, false, Some(secs(t0, 1800)));
    assert_eq!(s.next_deadline(), Some(secs(t0, 1800)));
    assert!(!s.due(secs(t0, 1799)).evict);
    assert!(s.due(secs(t0, 1800)).evict);
    // The pass left the deadline in the past (a candidate it could not evict).
    let now = secs(t0, 1800);
    s.eviction_pass_done(now, Some(secs(t0, 1700)));
    assert_eq!(s.next_deadline(), Some(now + EVICT_RETRY));
    // A deadline in the future is kept; no candidates clears it.
    s.eviction_pass_done(now, Some(secs(t0, 3600)));
    assert_eq!(s.next_deadline(), Some(secs(t0, 3600)));
    s.eviction_pass_done(now, None);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn the_nearest_deadline_wins() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, Some(TIMEOUT));
    s.trimmed();
    s.observe(t0, 0, true, Some(secs(t0, 100)));
    assert_eq!(s.next_deadline(), Some(secs(t0, 100)));
    s.observe(t0, 0, true, Some(secs(t0, 900)));
    assert_eq!(s.next_deadline(), Some(secs(t0, 600)));
}

#[test]
fn memory_freed_trims_when_idle_and_waits_while_busy() {
    let t0 = Instant::now();
    let mut s = IdleSchedule::new(t0, None);
    s.trimmed();
    assert_eq!(s.next_deadline(), None);

    let freed_idle = secs(t0, 30);
    s.memory_freed(freed_idle);
    assert_eq!(s.next_deadline(), Some(freed_idle + TRIM_DELAY));
    assert!(!s.due(freed_idle).trim);
    assert!(s.due(freed_idle + TRIM_DELAY).trim);
    s.trimmed();
    assert_eq!(s.next_deadline(), None);

    s.observe(secs(t0, 60), 1, false, None);
    s.memory_freed(secs(t0, 65));
    assert_eq!(s.next_deadline(), None);
}
