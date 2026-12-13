//! `pled stats`: what the running daemon is holding and what it is paying.
//!
//! Read-only, on demand, and never polled. Every number here is an atomic the
//! daemon already keeps because the work needed it anyway — queue depth, admit
//! waits, store exec time — so an idle daemon pays nothing to be measurable, and
//! a spike is visible even if it lasted a single call.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_tui::render_metrics::{self, RenderStats};
use pled_harness_types::{
    AgentLaunchStats, GUI_RENDER_REPORT, GuiRenderStats, HistogramSnapshot, ProviderStats, Reply,
    Request, RuntimeStats, StoreStats,
};

pub fn run(socket: Option<PathBuf>, paths: Paths, json: bool) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    rt.block_on(async move {
        // Resolved before `paths` is moved into the client options, and only
        // the path — the file is still read below, after the daemon reply, so a
        // client that writes its report while this command is connecting is
        // still seen.
        let state_dir = paths.state_dir.clone();

        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, _events_rx) = Client::connect(client_opts)
            .await
            .with_context(|| t!("cli-stats-connect-failed"))?;

        let reply = client
            .request(Request::RuntimeStats)
            .await
            .with_context(|| t!("cli-stats-read-failed"))?;

        let (core, providers) = match reply {
            Reply::RuntimeStats { stats } => (stats.core, stats.providers),
            Reply::Error { message } => {
                bail!("{}", t!("cli-stats-daemon-error", message = message))
            }
            other => bail!(
                "{}",
                t!("cli-unexpected-reply", reply = format!("{other:?}"))
            ),
        };

        // Client snapshots outlive the process that wrote them. Keep `render`
        // as the terminal report for existing JSON consumers.
        let (render, gui_render) = read_frames(&state_dir);

        if json {
            let payload = serde_json::json!({
                "core": core,
                "providers": providers,
                "render": render,
                "gui_render": gui_render,
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
            return Ok(());
        }
        print_report(&core, &providers);
        print_render("TUI", render.as_ref().map(|r| (r.sampled_at_ms, r.draws)));
        if let Some(render) = render.as_ref().filter(|r| r.draws > 0) {
            print_tui_frames(render);
        }
        print_render(
            "GUI",
            gui_render
                .as_ref()
                .map(|r| (r.sampled_at_ms, r.frame.count)),
        );
        if let Some(gui) = gui_render.as_ref().filter(|r| r.frame.count > 0) {
            print_hist(&format!("  {}", t!("cli-stats-gui-frame")), &gui.frame);
            print_hist(&format!("  {}", t!("cli-stats-gui-layout")), &gui.layout);
            print_hist(&format!("  {}", t!("cli-stats-gui-paint")), &gui.paint);
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "stats_render_tests.rs"]
mod stats_render_tests;

fn read_frames(dir: &Path) -> (Option<RenderStats>, Option<GuiRenderStats>) {
    let tui = render_metrics::read_report(&dir.join("render-metrics.json"));
    let gui = std::fs::File::open(dir.join(GUI_RENDER_REPORT))
        .ok()
        .and_then(|file| serde_json::from_reader(std::io::BufReader::new(file.take(4096))).ok());
    (tui, gui)
}

fn print_report(core: &RuntimeStats, providers: &ProviderStats) {
    println!("{}", t!("cli-stats-resident-header"));
    println!(
        "  {}",
        t!(
            "cli-stats-resident-summary",
            sessions = core.sessions_resident,
            agents = core.agents_resident,
            running = core.agents_running,
            bytes = human_bytes(core.transcript_bytes),
            items = core.transcript_items
        )
    );
    println!();

    println!("{}", t!("cli-stats-store-header"));
    println!(
        "  {}",
        t!(
            "cli-stats-store-calls",
            completed = core.store.completed,
            refused = core.store.refused,
            faults = core.store.faults,
            depth = core.store.queue_depth,
            peak = core.store.queue_high_water
        )
    );
    println!(
        "  {}",
        t!(
            "cli-stats-store-commits",
            batches = core.store.batches,
            completed = core.store.completed,
            batch = mean_batch_size(&core.store)
        )
    );
    print_hist(
        &format!("  {}", t!("cli-stats-store-wait")),
        &core.store.wait,
    );
    print_hist(
        &format!("  {}", t!("cli-stats-store-exec")),
        &core.store.exec,
    );
    print_hist(
        &format!("  {}", t!("cli-stats-store-commit")),
        &core.store.commit,
    );
    println!("  {}", explain_store(&core.store));
    println!();

    println!(
        "{}",
        t!("cli-stats-providers-header", count = providers.governors)
    );
    println!(
        "  {}",
        t!(
            "cli-stats-providers-ceiling",
            in_flight = providers.high_water_in_flight,
            queued_peak = providers.high_water_queued,
            admitted = providers.admitted,
            queued = providers.queued_admissions,
            refused = providers.refused
        )
    );
    if providers.wait_count == 0 {
        println!("  {}", t!("cli-stats-providers-wait-none"));
    } else {
        println!(
            "  {}",
            t!(
                "cli-stats-providers-wait",
                count = providers.wait_count,
                queued = providers.queued_admissions,
                max = providers.wait_max_micros,
                mean = providers.wait_total_micros / providers.wait_count.max(1)
            )
        );
    }
    if providers.cooldown_entries > 0 {
        println!(
            "  {}",
            t!(
                "cli-stats-providers-cooldowns",
                count = providers.cooldown_entries
            )
        );
    }
    println!();

    println!("{}", t!("cli-stats-opens-header"));
    if core.resume.count == 0 {
        println!("  {}", t!("cli-stats-opens-none"));
    } else {
        print_hist(&format!("  {}", t!("cli-stats-opens-hist")), &core.resume);
    }
    println!(
        "  {}",
        t!("cli-stats-history-pages", count = core.history_pages)
    );
    print_launch(&core.launches);
}

/// The client's frame path. Kept apart from the daemon's numbers because it
/// comes from a different process and a different lifetime: this is the run that
/// just quit, and the rest of the report is whatever the daemon is holding right
/// now. Mixing them would invite reading a two-hour-old client as the cost of
/// the current one.
fn print_render(surface: &str, sample: Option<(u64, u64)>) {
    println!();
    match sample {
        None => {
            println!("{}", t!("cli-stats-render-no-client", surface = surface));
            println!(
                "  {}",
                t!("cli-stats-render-no-client-hint", surface = surface)
            );
        }
        Some((_, 0)) => println!("{}", t!("cli-stats-render-no-frames", surface = surface)),
        Some((at, _)) => println!(
            "{}",
            t!(
                "cli-stats-render-header",
                surface = surface,
                age = age_ms(at)
            )
        ),
    }
}

fn print_tui_frames(render: &RenderStats) {
    println!(
        "  {}",
        t!(
            "cli-stats-render-draws",
            draws = render.draws,
            content = render.content_draws,
            anim = render.anim_draws,
            dropped = render.dropped_frames
        )
    );
    print_hist(
        &format!("  {}", t!("cli-stats-render-frame")),
        &render.frame,
    );
    print_hist(
        &format!("  {}", t!("cli-stats-render-layout")),
        &render.layout,
    );
    print_hist(
        &format!("  {}     ", t!("cli-stats-render-backend")),
        &render.backend,
    );
    if render.resize_frames > 0 {
        println!(
            "  {}",
            t!("cli-stats-render-resize", count = render.resize_frames)
        );
        println!("  {}", t!("cli-stats-render-resize-note"));
    }
    let last_backlog = render
        .stream_backlog
        .map_or_else(|| t!("cli-stats-render-backlog-none"), |v| v.to_string());
    println!(
        "  {}",
        t!(
            "cli-stats-render-cadence",
            cadence = render.cadence_multiplier,
            peak = render.stream_backlog_high_water,
            last = last_backlog
        )
    );
    println!("  {}", explain_render(render));
}

/// What the frame numbers say about the client, in the order a reader needs
/// them: is the animation being stretched, and if so is that the client being
/// slow or the report catching a resize.
fn explain_render(render: &RenderStats) -> String {
    if render.frame.count == 0 {
        return t!("cli-stats-explain-render-no-frames");
    }
    let p50 = render.frame.quantile_micros(0.50);
    let p99 = render.frame.quantile_micros(0.99);
    let layout_p50 = render.layout.quantile_micros(0.50);
    let backend_p50 = render.backend.quantile_micros(0.50);

    let cadence = if render.cadence_multiplier > 1 {
        t!(
            "cli-stats-explain-render-stretched",
            cadence = render.cadence_multiplier
        )
    } else {
        t!("cli-stats-explain-render-nominal")
    };

    // The resize verdict comes first because it is the one that would
    // otherwise be misread: a couple of window drags can put a slow frame in
    // every distribution without the client being slow.
    if render.resize_frames * 2 > render.draws {
        return t!("cli-stats-explain-render-resize", cadence = cadence);
    }
    if backend_p50 > layout_p50 * 2 && backend_p50 > 5_000 {
        return t!(
            "cli-stats-explain-render-backend",
            cadence = cadence,
            backend = backend_p50,
            layout = layout_p50
        );
    }
    if layout_p50 > 5_000 {
        return t!(
            "cli-stats-explain-render-layout",
            cadence = cadence,
            layout = layout_p50,
            backend = backend_p50
        );
    }
    if render.dropped_frames > render.draws {
        return t!(
            "cli-stats-explain-render-dropped",
            cadence = cadence,
            p50 = p50,
            p99 = p99
        );
    }
    t!(
        "cli-stats-explain-render-healthy",
        cadence = cadence,
        p50 = p50,
        p99 = p99
    )
}

/// Human-readable age of a sample, so a report that outlived its window is
/// legible instead of silently current. Renders the raw number if it is absurd
/// (clock skew, a corrupt value) rather than printing nonsense like "-3s".
fn age_ms(sampled_at_ms: u64) -> String {
    let now = pled_harness_types::time::now_ms();
    match now.checked_sub(sampled_at_ms) {
        Some(age) if age < 60_000 => t!("cli-stats-age-secs", count = age / 1000),
        Some(age) if age < 3_600_000 => t!("cli-stats-age-mins", count = age / 60_000),
        Some(age) if age < 86_400_000 => t!("cli-stats-age-hours", count = age / 3_600_000),
        Some(age) => t!("cli-stats-age-days", count = age / 86_400_000),
        // A timestamp in the future means the clocks disagree; say so rather
        // than pretending it is fresh.
        None => t!("cli-stats-age-future"),
    }
}

fn print_launch(launch: &AgentLaunchStats) {
    println!();
    println!("{}", t!("cli-stats-launch-header"));
    if launch.spawns == 0 && launch.refused == 0 {
        println!("  {}", t!("cli-stats-launch-none"));
        return;
    }
    println!(
        "  {}",
        t!(
            "cli-stats-launch-counts",
            spawned = launch.spawns,
            refused = launch.refused
        )
    );
    print_hist(
        &format!("  {}", t!("cli-stats-launch-resolve")),
        &launch.resolve,
    );
    print_hist(
        &format!("  {}  ", t!("cli-stats-launch-open")),
        &launch.session_open,
    );
    print_hist(
        &format!("  {}            ", t!("cli-stats-launch-ready")),
        &launch.ready,
    );
    print_hist(
        &format!("  {}          ", t!("cli-stats-launch-first")),
        &launch.prompt_to_first,
    );
    println!("  {}", explain_launch(launch));
}

/// Which stage is the slow one. The distinction is the whole point of the
/// split: stages 1-3 are local work this codebase controls, and stage 4 is the
/// model round-trip plus whatever queue was ahead of it, which no local tuning
/// moves.
///
/// Both bounds are absolute rather than pure ratios, because the ratios alone
/// are misleading: on a fast launch the local work is most of the call, and
/// calling that "local slowness" would name a cause for a cost nobody is
/// waiting on. The thresholds are the point at which a human would actually
/// notice — a second to hand a subagent off, two seconds to hear from it.
fn explain_launch(launch: &AgentLaunchStats) -> String {
    const SLOW_READY_MICROS: u64 = 1_000_000;
    const SLOW_FIRST_MICROS: u64 = 2_000_000;

    if launch.ready.count == 0 {
        return t!("cli-stats-launch-idle");
    }
    let local = launch.resolve.mean_micros() + launch.session_open.mean_micros();
    let ready = launch.ready.mean_micros();
    let first = launch.prompt_to_first.mean_micros();
    if first >= SLOW_FIRST_MICROS {
        return t!(
            "cli-stats-launch-provider-bound",
            first = first,
            ready = ready
        );
    }
    if ready >= SLOW_READY_MICROS && local.saturating_mul(2) > ready {
        return t!("cli-stats-launch-local", local = local, ready = ready);
    }
    t!("cli-stats-launch-healthy", ready = ready, first = first)
}

fn print_hist(label: &str, hist: &HistogramSnapshot) {
    if hist.count == 0 {
        println!("{}", t!("cli-stats-hist-no-samples", label = label));
        return;
    }
    println!(
        "{}",
        t!(
            "cli-stats-hist-row",
            label = label,
            count = hist.count,
            mean = hist.mean_micros(),
            p50 = hist.quantile_micros(0.50),
            p99 = hist.quantile_micros(0.99),
            max = hist.max_micros
        )
    );
}

fn human_bytes(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    match bytes {
        b if b >= MIB => t!(
            "cli-stats-bytes-mib",
            value = format!("{:.1}", b as f64 / MIB as f64)
        ),
        b if b >= 1024 => t!(
            "cli-stats-bytes-kib",
            value = format!("{:.1}", b as f64 / 1024.0)
        ),
        b => t!("cli-stats-bytes-b", value = b),
    }
}

/// Calls per commit. At 1 the grouping is not happening and the store is back to
/// paying a commit per call, which is the number that says whether a deeper batch
/// would buy anything.
fn mean_batch_size(store: &StoreStats) -> String {
    if store.batches == 0 {
        return t!("cli-stats-na");
    }
    format!("{:.1}", store.completed as f64 / store.batches as f64)
}

/// What each call actually paid for the commit it shared, in microseconds. The
/// commit histogram is per batch, so this is the per-batch total spread over the
/// calls the batch carried.
fn commit_per_call_micros(store: &StoreStats) -> u64 {
    store.commit.total_micros / store.completed.max(1)
}

/// The store half of the report is what settles "is the database the
/// bottleneck". Three costs, and they call for different answers:
///
/// - A `wait` far above `exec` means the writer is the constraint, not the disk:
///   the calls queue up behind each other while each one is cheap. No storage
///   engine helps; only a wider writer or a shallower one does.
/// - A `commit` that is still milliseconds *after* it has been divided among the
///   calls of its batch means the disk is the constraint. That is the case
///   `synchronous=NORMAL` is meant to remove, so when it shows up anyway the
///   thing to look at is the checkpoint, not the durability setting.
/// - Anything else is a store keeping up, and the numbers are there to prove it
///   rather than to be improved.
fn explain_store(store: &StoreStats) -> String {
    if store.exec.count == 0 {
        return t!("cli-stats-store-idle");
    }
    let exec_mean = store.exec.mean_micros();
    let wait_mean = store.wait.mean_micros();
    let per_call = commit_per_call_micros(store);
    if wait_mean > exec_mean * 4 && wait_mean > 1_000 {
        t!(
            "cli-stats-store-writer-bound",
            wait = wait_mean,
            exec = exec_mean
        )
    } else if per_call > 1_000 {
        t!(
            "cli-stats-store-commit-bound",
            per_call = per_call,
            batch = mean_batch_size(store)
        )
    } else {
        t!(
            "cli-stats-store-healthy",
            exec = exec_mean,
            wait = wait_mean,
            per_call = per_call,
            batch = mean_batch_size(store)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_store_says_so_rather_than_guessing() {
        assert_eq!(explain_store(&StoreStats::default()), "store: idle");
    }

    #[test]
    fn a_deep_queue_is_named_as_writer_bound() {
        let mut store = StoreStats::default();
        store.exec.count = 100;
        store.exec.total_micros = 100 * 200; // 200us of work
        store.wait.count = 100;
        store.wait.total_micros = 100 * 50_000; // 50ms queued
        let text = explain_store(&store);
        assert!(text.contains("writer-bound"), "{text}");
    }

    #[test]
    fn a_slow_commit_is_named_as_commit_not_as_durability_to_trade_away() {
        let mut store = StoreStats::default();
        store.exec.count = 100;
        store.exec.total_micros = 100 * 200; // 200us of work per call
        store.wait.count = 100;
        store.wait.total_micros = 100 * 50; // 50us queued
        // Ten commits of 100ms each, shared by a hundred calls: 10ms of commit
        // per call, which is the number that has to move.
        store.batches = 10;
        store.completed = 100;
        store.commit.count = 10;
        store.commit.total_micros = 10 * 100_000;
        let text = explain_store(&store);
        assert!(text.contains("commit-bound"), "{text}");
        assert!(
            text.contains("synchronous=NORMAL is already in force"),
            "the verdict must not offer a lever that is already pulled: {text}"
        );
    }

    #[test]
    fn a_grouped_store_reports_what_the_batching_bought() {
        let mut store = StoreStats::default();
        store.exec.count = 128;
        store.exec.total_micros = 128 * 200;
        store.wait.count = 128;
        store.wait.total_micros = 128 * 900;
        // Two commits for 128 calls, 4ms each.
        store.batches = 2;
        store.completed = 128;
        store.commit.count = 2;
        store.commit.total_micros = 2 * 4_000;
        assert_eq!(mean_batch_size(&store), "64.0");
        assert_eq!(commit_per_call_micros(&store), 62);
        let text = explain_store(&store);
        assert!(text.contains("healthy"), "{text}");
        assert!(text.contains("batches of 64.0"), "{text}");
    }

    #[test]
    fn a_store_with_no_commits_yet_does_not_divide_by_zero() {
        let mut store = StoreStats::default();
        store.exec.count = 1;
        store.exec.total_micros = 10;
        assert_eq!(mean_batch_size(&store), "n/a");
        assert_eq!(commit_per_call_micros(&store), 0);
    }

    #[test]
    fn byte_counts_are_human_readable() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2.0 KiB");
        assert_eq!(human_bytes(3 * 1024 * 1024), "3.0 MiB");
    }
}

#[cfg(test)]
mod launch_tests {
    use super::{AgentLaunchStats, explain_launch};
    use pled_harness_types::HistogramSnapshot;

    fn hist(count: u64, total_micros: u64) -> HistogramSnapshot {
        HistogramSnapshot {
            count,
            total_micros,
            ..HistogramSnapshot::default()
        }
    }

    fn launch(resolve: u64, session_open: u64, ready: u64, first: u64) -> AgentLaunchStats {
        AgentLaunchStats {
            spawns: 128,
            refused: 0,
            resolve: hist(128, 128 * resolve),
            session_open: hist(128, 128 * session_open),
            ready: hist(128, 128 * ready),
            prompt_to_first: hist(128, 128 * first),
        }
    }

    /// The verdict's whole job is to keep the two causes apart. Local work and
    /// the model round-trip have opposite fixes, so naming the wrong one sends
    /// whoever reads this down the wrong path.
    #[test]
    fn a_slow_model_is_not_reported_as_a_slow_spawn() {
        // A real round trip: seconds, not the milliseconds a local call takes.
        let text = explain_launch(&launch(50, 100, 200, 9_000_000));
        assert!(text.contains("provider-bound"), "{text}");
        assert!(!text.contains("local"), "{text}");
    }

    #[test]
    fn a_slow_local_path_is_reported_as_local() {
        // A second to hand the subagent off, most of it ours, and the model
        // answers quickly — the shape that local tuning actually fixes.
        let text = explain_launch(&launch(400_000, 500_000, 1_000_000, 1_100_000));
        assert!(text.contains("local"), "{text}");
    }

    #[test]
    fn a_fast_launch_says_so() {
        let text = explain_launch(&launch(30, 90, 150, 1_200));
        assert!(text.contains("healthy"), "{text}");
    }

    #[test]
    fn a_daemon_that_never_spawned_is_not_reported_as_broken() {
        let idle = AgentLaunchStats::default();
        assert!(
            explain_launch(&idle).contains("idle"),
            "{}",
            explain_launch(&idle)
        );
    }
}
