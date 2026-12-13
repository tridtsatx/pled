//! The model picker drawn at 120x34, cell for cell where the layout pins a
//! position; colours under a pinned truecolor theme.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::style::Color;

use pled_harness_render::{ColorMode, Theme, display_width};
use pled_harness_types::{
    AuthState, Config, Effort, ModelFlags, ModelInfo, ModelRoute, Pricing, ProviderAuthInfo,
    SessionId, SessionMeta,
};

use crate::state::AppState;

const W: u16 = 120;
const H: u16 = 34;
/// The sidebar rule's column and the body's first text column.
const RULE: u16 = 25;
const BODY: u16 = 27;
/// The divider above the footer.
const DIVIDER: u16 = 30;

fn model(provider: &str, id: &str, name: &str, ctx: Option<u32>, price: (f64, f64)) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_string(),
        context_window: ctx,
        supports_reasoning: true,
        supports_vision: true,
        pricing: Some(Pricing {
            input_per_m: price.0,
            output_per_m: price.1,
            cache_read_per_m: None,
            cache_write_per_m: None,
            ..Pricing::default()
        }),
        ..Default::default()
    }
}

fn auth(id: &str, name: &str, kind: &str, state: AuthState) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_string(),
        display_name: name.to_string(),
        auth_kind: kind.to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: vec!["me".to_string()],
        active: Some("me".to_string()),
    }
}

/// On `anthropic/claude-opus-5-5` at `high`, 300k of context already held,
/// a gateway whose rows the reference catalog filled, a few recents and
/// favourites, two providers to sign in to, more models than the list holds.
fn mock_state() -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), W, H);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.awaiting_snapshot = false;
    state.theme = Theme::truecolor();
    state.color_mode = ColorMode::Truecolor;
    state.truecolor = true;
    state.meta = Some(SessionMeta {
        effort: Effort::High,
        mode: pled_harness_types::Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_models"),
            std::path::PathBuf::from("/tmp"),
            ModelRoute::new("anthropic", "claude-opus-5-5"),
        )
    });
    state.rail.usage.context_tokens = 300_000;
    let mut opus = model(
        "anthropic",
        "claude-opus-5-5",
        "Claude Opus 5.5",
        Some(1_000_000),
        (5.0, 25.0),
    );
    opus.max_output = Some(128_000);
    opus.intelligence = Some(57.6);
    opus.tokens_per_sec = Some(93.0);
    if let Some(pricing) = opus.pricing.as_mut() {
        pricing.cache_read_per_m = Some(0.5);
    }
    let mut old = model(
        "anthropic",
        "claude-opus-4-1",
        "Claude Opus 4.1",
        Some(200_000),
        (15.0, 75.0),
    );
    old.supports_vision = false;
    // A gateway's bare row: no window, no price stated.
    let mut bare = model("bubna", "local-thing", "Local Thing", None, (0.0, 0.0));
    bare.pricing = None;
    let mut gpt = model(
        "bubna",
        "openai/gpt-5.5",
        "GPT-5.5",
        Some(1_050_000),
        (0.0, 0.0),
    );
    gpt.intelligence = Some(38.4);
    state.models = vec![
        opus,
        model(
            "anthropic",
            "claude-sonnet-5-5",
            "Claude Sonnet 5.5",
            Some(1_000_000),
            (3.0, 15.0),
        ),
        old,
        gpt,
        bare,
        model(
            "openai",
            "gpt-5.5-mini",
            "GPT-5.5 Mini",
            Some(400_000),
            (0.4, 3.0),
        ),
    ];
    state.models.extend((1..=20).map(|n| {
        model(
            "google",
            &format!("gemini-{n:02}"),
            "Gemini",
            Some(1_000_000),
            (2.0, 12.0),
        )
    }));
    state.auth_providers = vec![
        auth("anthropic", "Anthropic", "oauth", AuthState::Configured),
        auth("openai", "OpenAI", "api_key", AuthState::Configured),
        auth("google", "Google", "oauth", AuthState::Configured),
        auth("xai", "xAI", "api_key", AuthState::NotConfigured),
        auth("mistral", "Mistral", "api_key", AuthState::NotConfigured),
    ];
    state.recent_models = vec![
        "anthropic/claude-opus-5-5".to_string(),
        "bubna/openai/gpt-5.5".to_string(),
    ];
    state.model_flags.clear();
    for key in ["anthropic/claude-opus-5-5", "anthropic/claude-sonnet-5-5"] {
        state.model_flags.insert(
            key.to_string(),
            ModelFlags {
                zdr_capable: false,
                favorite: true,
            },
        );
    }
    crate::commands::execute(&mut state, "/model");
    (state, dir)
}

fn render(state: &mut AppState) -> Buffer {
    render_at(state, W, H)
}

fn render_at(state: &mut AppState, w: u16, h: u16) -> Buffer {
    // Mark the layer seen, so the picker is drawn full size rather than the
    // first frame of its unfold.
    state.last_focus_key = crate::ui::focus_key(&state.focus);
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("terminal");
    terminal
        .draw(|frame| {
            let prepared = crate::ui::prepare_frame(frame.area(), state, Instant::now());
            crate::ui::draw(frame, state, &prepared);
        })
        .expect("draw");
    terminal.backend().buffer().clone()
}

fn line(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

/// Cells `x0..=x1` of row `y`.
fn cells(buffer: &Buffer, x0: u16, x1: u16, y: u16) -> String {
    (x0..=x1).map(|x| buffer[(x, y)].symbol()).collect()
}

/// The text from column `x` to the box's right border, trimmed at the end.
fn from(buffer: &Buffer, x: u16, y: u16) -> String {
    let text: String = (x..buffer.area.width - 2)
        .map(|x| buffer[(x, y)].symbol())
        .collect();
    text.trim_end().to_string()
}

fn find(buffer: &Buffer, needle: &str) -> Option<u16> {
    (0..buffer.area.height).find(|y| line(buffer, *y).contains(needle))
}

/// The column `needle` starts at on row `y`.
fn column(buffer: &Buffer, y: u16, needle: &str) -> u16 {
    let row = line(buffer, y);
    row.find(needle)
        .map(|at| row[..at].chars().count() as u16)
        .unwrap_or(0)
}

fn key(state: &mut AppState, event: KeyEvent) {
    crate::keys::handle_key(state, event, Instant::now());
}

fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn the_glyphs_that_replace_omps_emoji_are_one_cell() {
    for glyph in ["✦", "◆", "≡", "★", "●", "○", "◫", "⏎", "⎋", "⌫", "⦸"] {
        assert_eq!(display_width(glyph), 1, "{glyph}");
    }
}

#[test]
fn the_picker_at_120x34() {
    let (mut state, _dir) = mock_state();
    let buffer = render(&mut state);
    let theme = Theme::truecolor();
    let fg = |x: u16, y: u16| buffer[(x, y)].fg;
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    let rgb = |style: ratatui::style::Style| style.fg.unwrap_or(Color::Reset);

    // The frame: title, opening chord, sidebar rule, divider, footer.
    let top = line(&buffer, 0);
    assert!(top.contains("╭─ Models ─"), "{top}");
    assert!(top.trim_end().ends_with("─ alt+p ─╮"), "{top}");
    assert_eq!(buffer[(RULE, 0)].symbol(), "┬");
    assert_eq!(buffer[(1, DIVIDER)].symbol(), "├");
    assert_eq!(buffer[(RULE, DIVIDER)].symbol(), "┴");
    assert_eq!(buffer[(118, 33)].symbol(), "╯");

    // Sidebar: Roles, All, Favourites, signed-in providers, then the ones to
    // sign in to, counts right-aligned against the rule.
    assert_eq!(
        cells(&buffer, 3, 23, 1),
        format!("◆ Roles{}1/7", " ".repeat(11))
    );
    assert_eq!(
        cells(&buffer, 3, 23, 2),
        format!("≡ All models{}26", " ".repeat(7))
    );
    assert_eq!(
        cells(&buffer, 3, 23, 3),
        format!("★ Favourites{}2", " ".repeat(8))
    );
    assert_eq!(
        cells(&buffer, 3, 23, 5),
        format!("● anthropic{}3", " ".repeat(9))
    );
    assert_eq!(
        cells(&buffer, 3, 23, 6),
        format!("● bubna{}2", " ".repeat(13))
    );
    assert_eq!(fg(3, 5), rgb(theme.green), "a signed-in dot is green");
    let xai = find(&buffer, "○ xai").expect("xai");
    assert_eq!(fg(3, xai), rgb(theme.faint), "a sign-in is dim");
    assert!(find(&buffer, "○ mistral").is_some_and(|y| y < xai));
    // The active scope is accent; the list has the focus, so no bar there.
    assert_eq!(fg(5, 2), rgb(theme.accent));
    assert_ne!(bg(4, 2), theme.selected_bg.bg.unwrap_or(Color::Reset));

    // The body's head: scope line, kind tabs, search.
    assert_eq!(from(&buffer, BODY, 1), "All models · 26 models");
    let tabs = from(&buffer, BODY, 2);
    assert!(
        tabs.starts_with("Kind:  all  chat  image  tts  stt  embedding  rerank  video  other"),
        "{tabs}"
    );
    assert!(tabs.ends_with("alt+←/→"), "{tabs}");
    let all = column(&buffer, 2, " all ");
    assert_eq!(bg(all, 2), rgb(theme.accent), "the active tab is the chip");
    assert_eq!(from(&buffer, BODY, 3), "⌕ type to search");

    // The list: recents, the rule, the rest. Columns: intelligence, speed,
    // window, price — omp's order, right-aligned.
    let first = from(&buffer, BODY, 5);
    assert!(
        first.starts_with("❯ anthropic/claude-opus-5-5 ● ★"),
        "{first}"
    );
    assert!(first.contains("✦ 58  ~93t/s    1M ◫   $5/25  "), "{first}");
    assert_eq!(
        bg(BODY - 1, 5),
        theme.selected_bg.bg.unwrap_or(Color::Reset)
    );
    assert_eq!(fg(BODY + 2, 5), rgb(theme.faint), "provider/ is faint");
    let gpt = from(&buffer, BODY, 6);
    assert!(gpt.starts_with("  bubna/openai/gpt-5.5"), "{gpt}");
    assert!(gpt.contains("✦ 38            1M ◫    free  "), "{gpt}");
    assert!(
        from(&buffer, BODY, 7).starts_with("  ────"),
        "the rule under recents"
    );
    let bare = find(&buffer, "bubna/local-thing").expect("the bare row");
    assert!(
        from(&buffer, BODY, bare).contains("— ◫       —  "),
        "unknown window and price: {}",
        from(&buffer, BODY, bare)
    );
    let old = find(&buffer, "claude-opus-4-1").expect("the old opus row");
    assert!(line(&buffer, old).contains("claude-opus-4-1  ⦸ context > 200k"));
    assert!(find(&buffer, "more").is_some_and(|y| line(&buffer, y).contains("… ")));
    assert_eq!(buffer[(117, 5)].symbol(), "┃", "the scrollbar");

    // The detail lines under the list.
    // Cut at the body's width, prose last.
    assert!(from(&buffer, BODY, 28).starts_with(
        "Claude Opus 5.5 · 1M ctx · 128k out · $5 / $25 per M · reasoning · vision · ✦ 58 · ~93t"
    ));
    let chips = from(&buffer, BODY, 29);
    assert!(
        chips.starts_with("● current · ★ favourite · recently used · thinking low medium high"),
        "{chips}"
    );

    // The footer: omp's hints, then Pled Harness's chords.
    assert_eq!(
        from(&buffer, 3, 31),
        "⏎ use or assign · ↑/↓ models · ← providers · type to search · alt+←/→ kind · F5 refresh · ⎋ close"
    );
    let chords = from(&buffer, 3, 32);
    assert!(
        chords.starts_with(
            "alt+f favourite · alt+z zdr · alt+k reasoning/vision · alt+c compaction · alt+a account · alt+x sign out"
        ),
        "{chords}"
    );
}

/// ← hands the focus to the sidebar: the bar moves there, the footer says so.
#[test]
fn the_sidebar_takes_the_focus() {
    let (mut state, _dir) = mock_state();
    key(&mut state, plain(KeyCode::Left));
    key(&mut state, plain(KeyCode::Down));
    let buffer = render(&mut state);
    let theme = Theme::truecolor();
    assert_eq!(
        buffer[(4, 3)].bg,
        theme.selected_bg.bg.unwrap_or(Color::Reset)
    );
    assert_eq!(from(&buffer, BODY, 1), "Favourites · 2 models");
    assert!(from(&buffer, 3, 31).starts_with("↑/↓ providers · → models"));
    assert!(
        !line(&buffer, 5).contains('❯'),
        "no pointer in an unfocused list"
    );
}

/// Enter opens the strip in the footer: the roles first, the session's
/// thinking levels under them.
#[test]
fn the_strip_replaces_the_footer() {
    let (mut state, _dir) = mock_state();
    key(&mut state, plain(KeyCode::Enter));
    let buffer = render(&mut state);
    let roles = from(&buffer, 3, 31);
    assert!(
        roles.starts_with("use for    ● this session    default    compaction    title    explain"),
        "{roles}"
    );
    let theme = Theme::truecolor();
    let session = column(&buffer, 31, "● this session");
    assert_eq!(
        buffer[(session, 31)].bg,
        theme.accent.fg.unwrap_or(Color::Reset)
    );
    let thinking = from(&buffer, 3, 32);
    assert!(
        thinking.starts_with("thinking   ◔ low   ◑ med   ◒ high   ◕ xhigh   ◉ max"),
        "{thinking}"
    );
    assert!(thinking.ends_with("←/→ choose · ↑/↓ row · ⏎ apply · ⎋ keep"));
    // On a config role the thinking row has nothing to set.
    key(&mut state, plain(KeyCode::Right));
    key(&mut state, plain(KeyCode::Right));
    let buffer = render(&mut state);
    assert!(from(&buffer, 3, 32).starts_with("thinking  set for this session only"));
}

/// A provider that needs a sign-in: its scope is the sign-in.
#[test]
fn a_provider_to_sign_in_to_shows_how() {
    let (mut state, _dir) = mock_state();
    key(&mut state, plain(KeyCode::Left));
    for _ in 0..20 {
        key(&mut state, plain(KeyCode::Down));
    }
    let buffer = render(&mut state);
    assert_eq!(from(&buffer, BODY, 1), "xAI · needs a sign-in");
    assert_eq!(from(&buffer, BODY, 5), "xAI needs a sign-in · api key");
    assert_eq!(from(&buffer, BODY, 7), "❯ ⏎ sign in");
    assert!(from(&buffer, 3, 31).starts_with("⏎ sign in · ↑/↓ providers"));
}

/// The Roles scope lists every slot with what holds it.
#[test]
fn the_roles_view_lists_the_slots() {
    let (mut state, _dir) = mock_state();
    state.config.context.compaction_model = Some("bubna/openai/gpt-5.5".to_string());
    key(&mut state, plain(KeyCode::Left));
    key(&mut state, plain(KeyCode::Up));
    key(&mut state, plain(KeyCode::Up));
    key(&mut state, plain(KeyCode::Right));
    let buffer = render(&mut state);
    assert_eq!(
        cells(&buffer, 3, 23, 1),
        format!("◆ Roles{}2/7", " ".repeat(11))
    );
    let session = from(&buffer, BODY, 5);
    assert!(
        session.starts_with("❯ ● this session  anthropic/claude-opus-5-5  ◒ high"),
        "{session}"
    );
    assert!(
        session.ends_with("the model this session talks to"),
        "{session}"
    );
    let compaction = from(&buffer, BODY, 7);
    assert!(
        compaction.starts_with("  ● compaction    bubna/openai/gpt-5.5"),
        "{compaction}"
    );
    assert!(from(&buffer, BODY, 8).starts_with("  ○ title         → the session model"));
    assert!(from(&buffer, BODY, 10).starts_with("  ○ planner       → fusion off (set ui.fusion)"));
    assert!(from(&buffer, 3, 31).starts_with("⏎ pick a model · ⌫ clear · ↑/↓ roles"));
}

/// A box too narrow for the sidebar leaves it out; the scope line still says
/// where the list is.
#[test]
fn a_narrow_box_drops_the_sidebar() {
    let (mut state, _dir) = mock_state();
    let buffer = render_at(&mut state, 60, H);
    assert!(!line(&buffer, 0).contains('┬'), "{}", line(&buffer, 0));
    assert_eq!(from(&buffer, 3, 1), "All models · 26 models");
    let first = from(&buffer, 3, 5);
    assert!(first.starts_with("❯ anthropic/claude"), "{first}");
    assert!(first.contains("$5/25"), "{first}");
}
