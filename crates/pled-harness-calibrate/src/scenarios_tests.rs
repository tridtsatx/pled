//! The scenarios and the analysis against a simulated cache of each shape: the profile the
//! run produces must be the shape the simulation has.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_types::{CacheGranularity, MidEditLoss};

use crate::fake::{FakeCache, Reasons, Shape};
use crate::measure::MidEdit;
use crate::options::Options;
use crate::record::MemorySink;
use crate::run::{Report, run};

pub(crate) fn opts() -> Options {
    let mut o = Options::new(7, "2026-12-11".to_string());
    o.history_tokens = 20_000;
    o.repeats = 3;
    o.appends = 3;
    o
}

pub(crate) async fn calibrate(fake: &FakeCache, opts: &Options) -> (Report, Arc<MemorySink>) {
    let sink = Arc::new(MemorySink::default());
    let report = run(fake, opts, sink.clone(), Some(100_000), &|_| {}).await;
    (report, sink)
}

#[tokio::test(start_paused = true)]
async fn an_exact_cache_is_found_exact_with_its_speed_and_minimum() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Exact), &opts()).await;
    assert!(
        report.measured.errors.is_empty(),
        "{:?}",
        report.measured.errors
    );
    let p = &report.calibrated.profile;
    assert_eq!(p.granularity, CacheGranularity::ExactToken);
    assert_eq!(p.p_hit, 1.0);
    // 20000 tokens/s of prefill, within the fit's noise.
    let tps = p.rewrite_tokens_per_s.expect("speed measured");
    assert!((17_000..=23_000).contains(&tps), "{tps}");
    // The fake reads from 512 tokens: the 520-token probe is the first to hit.
    assert!(
        (500..700).contains(&p.min_cacheable_tokens),
        "{}",
        p.min_cacheable_tokens
    );
    assert!(report.calibrated.unknown.contains(&"ttl_secs".to_string()));
}

#[tokio::test(start_paused = true)]
async fn every_exact_cut_reads_to_its_own_boundary_without_a_warming_probe() {
    let (report, sink) = calibrate(&FakeCache::new(Shape::Exact), &opts()).await;
    let cuts = &report.measured.cache.unwrap().cuts;
    assert_eq!(cuts.len(), 5);
    for cut in cuts {
        assert!(cut.kept > 0 && cut.read.abs_diff(cut.kept) <= 16, "{cut:?}");
    }
    let records = sink.0.lock().unwrap();
    let changes: Vec<_> = records
        .iter()
        .filter(|r| r.scenario == "cut" || r.scenario == "boundary")
        .collect();
    assert_eq!(changes.len(), 10);
    for (cut, boundary) in changes[..5].iter().zip(&changes[5..]) {
        assert_eq!(cut.scenario, "cut");
        assert_eq!(boundary.label, format!("pairs before {}", cut.label));
    }
}

#[tokio::test(start_paused = true)]
async fn a_ttl_shorter_than_every_gap_is_not_a_measured_lifetime() {
    let mut o = opts();
    o.ttl = true;
    let fake = FakeCache::new(Shape::Exact).with_ttl(Duration::from_secs(30));
    let (report, _) = calibrate(&fake, &o).await;
    assert_eq!(report.measured.ttl.len(), 6);
    let entry = report.entry("unknown", "gpt-6.2-sol");
    assert_eq!(entry.ttl_secs, None);
    assert!(entry.unknown.iter().any(|f| f == "ttl_secs"));
    assert_eq!(
        entry.channel,
        Some(pled_harness_provider::cache_priors::Channel::Unknown)
    );
}

#[tokio::test(start_paused = true)]
async fn a_stepped_cache_is_found_with_its_step() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Step(128)), &opts()).await;
    assert_eq!(
        report.calibrated.profile.granularity,
        CacheGranularity::Step { tokens: 128 }
    );
}

#[tokio::test(start_paused = true)]
async fn a_cache_that_resumes_only_at_request_ends_is_found_as_breakpoints() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Breakpoints), &opts()).await;
    assert!(matches!(
        report.calibrated.profile.granularity,
        CacheGranularity::Breakpoints { .. }
    ));
    let cuts = &report.measured.cache.as_ref().unwrap().cuts;
    assert_eq!(cuts.len(), 5);
    // The deep cut reads nothing, the near-tail one resumes at an earlier request's end.
    assert_eq!(cuts[0].read, 0);
    assert!(cuts[1].read > 0, "{cuts:?}");
}

#[tokio::test(start_paused = true)]
async fn a_coarse_block_cache_has_no_promise() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Coarse(8_000)), &opts()).await;
    assert_eq!(
        report.calibrated.profile.granularity,
        CacheGranularity::BestEffort
    );
}

#[tokio::test(start_paused = true)]
async fn a_flaky_cache_has_a_p_hit_below_one() {
    let (report, _) = calibrate(&FakeCache::new(Shape::Flaky), &opts()).await;
    let p_hit = report.calibrated.profile.p_hit;
    assert!((0.2..=0.8).contains(&p_hit), "{p_hit}");
}

#[tokio::test(start_paused = true)]
async fn the_ttl_probes_bracket_the_lifetime_and_a_refinement_narrows_it() {
    let mut o = opts();
    o.ttl = true;
    let fake = FakeCache::new(Shape::Exact).with_ttl(Duration::from_secs(10 * 60));
    let (report, _) = calibrate(&fake, &o).await;
    // Grid 3, 6, 16, 40, 65 min: read after 6, not after 16; the refinement probes 11 min.
    let p = &report.calibrated.profile;
    assert_eq!(p.ttl_secs, Some(360), "{:?}", report.calibrated.findings);
    let gaps: Vec<u32> = report.measured.ttl.iter().map(|t| t.gap_secs).collect();
    assert!(gaps.contains(&660), "{gaps:?}");
    assert!(
        report
            .calibrated
            .findings
            .iter()
            .any(|f| f.contains("not after 11m00s"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_cache_that_never_expires_in_the_grid_reports_the_longest_gap() {
    let mut o = opts();
    o.ttl = true;
    o.ttl_refine = false;
    let fake = FakeCache::new(Shape::Exact).with_ttl(Duration::from_secs(24 * 3600));
    let (report, _) = calibrate(&fake, &o).await;
    assert_eq!(report.calibrated.profile.ttl_secs, Some(65 * 60));
}

async fn mid_edit_of(reasons: Reasons) -> Report {
    calibrate(&FakeCache::new(Shape::Exact).with_reasons(reasons), &opts())
        .await
        .0
}

#[tokio::test(start_paused = true)]
async fn the_mid_edit_loss_follows_what_the_provider_does_with_kept_reasoning() {
    assert_eq!(
        mid_edit_of(Reasons::Bound)
            .await
            .calibrated
            .profile
            .mid_edit,
        MidEditLoss::Rejected
    );
    assert_eq!(
        mid_edit_of(Reasons::Required)
            .await
            .calibrated
            .profile
            .mid_edit,
        MidEditLoss::RequiresReasoning
    );
    assert_eq!(
        mid_edit_of(Reasons::Counted)
            .await
            .calibrated
            .profile
            .mid_edit,
        MidEditLoss::None
    );
    assert_eq!(
        mid_edit_of(Reasons::Dropped)
            .await
            .calibrated
            .profile
            .mid_edit,
        MidEditLoss::SilentDrop
    );
}

#[tokio::test(start_paused = true)]
async fn a_model_without_reasoning_leaves_the_mid_edit_unknown() {
    let report = mid_edit_of(Reasons::Never).await;
    assert_eq!(report.measured.mid_edit, Some(MidEdit::NoReasoning));
    assert!(report.calibrated.unknown.contains(&"mid_edit".to_string()));
}

#[tokio::test(start_paused = true)]
async fn every_request_is_recorded_without_prompt_text() {
    let (report, sink) = calibrate(&FakeCache::new(Shape::Exact), &opts()).await;
    let records = sink.0.lock().unwrap();
    assert!(records.len() > 20);
    assert!(records.iter().any(|r| r.scenario == "cut"));
    // No boundary probe goes out before a change it measures: it would warm the cache
    // exactly up to the change.
    let last_cut = records.iter().rposition(|r| r.scenario == "cut");
    let first_boundary = records.iter().position(|r| r.scenario == "boundary");
    assert!(first_boundary > last_cut, "{first_boundary:?} {last_cut:?}");
    let json = serde_json::to_string(&*records).unwrap();
    assert!(
        !json.contains("Calibration"),
        "the system prompt stays out of the record"
    );
    assert!(!json.contains("Q0:"), "so does the filler");
    drop(records);
    assert!(report.measured.errors.is_empty());
}
