use pled_harness_types::{ModelInfo, ModelRoute};

use super::*;

const QWEN_PAGE: &str = include_str!("../testdata/promo/qwen_token_plan_personal.md");

fn intl() -> &'static PromoSource {
    SOURCES
        .iter()
        .find(|s| s.providers.contains(&"alibaba-token-plan"))
        .expect("the intl source")
}

fn cn() -> &'static PromoSource {
    SOURCES
        .iter()
        .find(|s| s.providers.contains(&"alibaba-token-plan-cn"))
        .expect("the China source")
}

fn window(percent: u8) -> Promo {
    Promo {
        percent,
        from_min: 60,
        to_min: 120,
        utc_offset_min: 0,
        note: String::new(),
    }
}

fn row(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        ..ModelInfo::default()
    }
}

#[test]
fn without_a_page_the_shipped_table_decides() {
    let board = PromoBoard::default();
    let promo = board
        .promo_for("alibaba-token-plan", "qwen3.8-flash")
        .expect("in the table");
    assert_eq!(
        (promo.percent, promo.from_min, promo.to_min),
        (60, 1320, 480)
    );
    assert!(board.promo_for("alibaba-token-plan", "qwen4-max").is_none());
    assert!(board.promo_for("openai", "qwen3.8-flash").is_none());
}

#[test]
fn a_page_replaces_the_table_for_its_own_providers_only() {
    let board = PromoBoard::default();
    board.install(
        intl().url,
        vec![("qwen4-max".to_string(), window(30))],
        Duration::ZERO,
    );
    // The page decides alone for the intl plan: a new promo shows, an ended one is gone.
    assert_eq!(
        board
            .promo_for("alibaba-token-plan", "qwen4-max")
            .map(|p| p.percent),
        Some(30)
    );
    assert!(
        board
            .promo_for("alibaba-token-plan", "qwen3.8-flash")
            .is_none()
    );
    // The China plan has its own page and still follows the table.
    assert_eq!(
        board
            .promo_for("alibaba-token-plan-cn", "qwen3.8-flash")
            .map(|p| p.percent),
        Some(60)
    );
    // The tooltip keeps the table's note.
    let note = board
        .promo_for("alibaba-token-plan", "qwen4-max")
        .map(|p| p.note);
    assert_eq!(
        note,
        Some(crate::builtin_promos::note_for("alibaba-token-plan"))
    );
}

#[test]
fn a_page_older_than_the_limit_stops_deciding() {
    let board = PromoBoard::default();
    board.install(intl().url, Vec::new(), MAX_AGE + Duration::from_secs(60));
    assert!(
        board
            .promo_for("alibaba-token-plan", "qwen3.8-flash")
            .is_some(),
        "the table again"
    );
    board.install(intl().url, Vec::new(), Duration::from_secs(60));
    assert!(
        board
            .promo_for("alibaba-token-plan", "qwen3.8-flash")
            .is_none()
    );
}

#[test]
fn apply_sets_and_clears_the_window_on_rows() {
    let board = PromoBoard::default();
    let mut rows = vec![
        row("alibaba-token-plan", "qwen3.8-max"),
        row("alibaba-token-plan", "qwen4-max"),
        row("openai", "gpt-5"),
    ];
    rows[1].promo = Some(window(5));
    board.apply(&mut rows);
    assert_eq!(rows[0].promo.as_ref().map(|p| p.percent), Some(60));
    assert!(rows[1].promo.is_none(), "a stale window does not survive");
    assert!(rows[2].promo.is_none());
}

#[test]
fn the_qwen_page_is_read_and_a_page_without_the_anchor_is_not() {
    let page = read_page(intl(), QWEN_PAGE).expect("understood");
    assert_eq!(page.windows.len(), 6);
    assert!(read_page(intl(), "<html>Sign in to continue</html>").is_none());
    let silent = read_page(intl(), "Model ID table, no promos any more").expect("understood");
    assert!(
        silent.windows.is_empty(),
        "an understood page with none means none"
    );
    assert!(read_page(cn(), QWEN_PAGE).is_some());
}

#[test]
fn the_disk_copy_round_trips_and_is_cleaned_on_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("promos.json");
    assert!(load_disk(&path).expect("absent is empty").is_empty());

    let good = Fetched {
        url: intl().url.to_string(),
        fetched_at: now_secs(),
        windows: vec![
            ("qwen3.8-max".to_string(), window(60)),
            (
                "broken".to_string(),
                Promo {
                    percent: 0,
                    ..window(1)
                },
            ),
        ],
    };
    let unknown = Fetched {
        url: "https://example.invalid/page".to_string(),
        fetched_at: now_secs(),
        windows: vec![("x".to_string(), window(10))],
    };
    save_disk(&path, &[good, unknown]).expect("save");
    let loaded = load_disk(&path).expect("load");
    assert_eq!(
        loaded.len(),
        1,
        "a page this build does not know is dropped"
    );
    assert_eq!(loaded[0].windows.len(), 1, "an invalid window is dropped");

    std::fs::write(&path, vec![b' '; MAX_FILE_BYTES + 1]).expect("write");
    assert!(matches!(load_disk(&path), Err(PromoError::TooLarge(_))));
    std::fs::write(&path, "not json").expect("write");
    assert!(matches!(load_disk(&path), Err(PromoError::Parse(_))));
    std::fs::write(&path, r#"{"version":0,"pages":[]}"#).expect("write");
    assert!(load_disk(&path).expect("old version").is_empty());
}

#[tokio::test]
async fn ensure_reads_a_fresh_disk_copy_and_fetches_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("promos.json");
    let pages: Vec<Fetched> = SOURCES
        .iter()
        .map(|source| Fetched {
            url: source.url.to_string(),
            fetched_at: now_secs(),
            windows: vec![("qwen4-max".to_string(), window(30))],
        })
        .collect();
    save_disk(&path, &pages).expect("save");

    let board = Arc::new(PromoBoard::default());
    // Not enabled yet: nothing to read, nothing to start.
    board.ensure().await;
    assert!(board.promo_for("alibaba-token-plan", "qwen4-max").is_none());

    board
        .enable(path, Duration::from_secs(86_400), None)
        .expect("enable");
    board.ensure().await;
    assert_eq!(
        board
            .promo_for("alibaba-token-plan", "qwen4-max")
            .map(|p| p.percent),
        Some(30)
    );
    assert!(board.in_flight().is_none(), "every page is fresh: no fetch");
}
