use std::path::Path;

use pled_harness_types::{
    Config, DisabledInstructions, INSTRUCTIONS_WARN_TOKENS, InstructionFile, InstructionsInfo,
    TranscriptKind,
};

use super::*;
use crate::state::transcript::CellKind;

fn state(dir: &Path) -> ClientState {
    ClientState::with_paths(
        Config::default(),
        "test".into(),
        pled_harness_config::Paths::under(dir),
        false,
    )
}

fn notices(state: &ClientState) -> Vec<String> {
    state
        .transcript
        .cells
        .iter()
        .filter_map(|cell| match &cell.kind {
            CellKind::Item(TranscriptKind::Notice { text, .. }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn with_claude() -> InstructionsInfo {
    InstructionsInfo {
        disabled: vec![DisabledInstructions {
            target: "CLAUDE.md".into(),
            found: vec!["/p/CLAUDE.md".into(), "/CLAUDE.md".into()],
            count: 3,
        }],
        ..InstructionsInfo::default()
    }
}

fn large() -> InstructionsInfo {
    InstructionsInfo {
        files: vec![InstructionFile {
            path: "/p/AGENTS.md".into(),
            tokens: 4_000,
            cut: true,
        }],
        tokens: INSTRUCTIONS_WARN_TOKENS + 500,
        file_cap_chars: 16_000,
        total_cap_chars: 32_000,
        request_cost_usd: Some(0.0042),
        cache_rate: true,
        ..InstructionsInfo::default()
    }
}

#[test]
fn nothing_found_and_small_instructions_say_nothing() {
    let cwd = Path::new("/p");
    assert_eq!(found_notice(&InstructionsInfo::default(), cwd), None);
    assert_eq!(large_notice(&InstructionsInfo::default(), cwd), None);
}

#[test]
fn the_hint_names_the_files_and_the_command_that_enables_them() {
    let text = found_notice(&with_claude(), Path::new("/p")).expect("a hint");
    assert!(
        text.contains("  CLAUDE.md: CLAUDE.md, /CLAUDE.md, 1 more"),
        "{text}"
    );
    assert!(text.contains("/instructions enable CLAUDE.md"), "{text}");
}

#[test]
fn the_warning_gives_tokens_reasons_and_the_price_per_request() {
    let text = large_notice(&large(), Path::new("/p")).expect("a warning");
    assert!(text.contains("8500") || text.contains("8,500"), "{text}");
    assert!(
        text.contains("AGENTS.md is cut at") && text.contains("16000"),
        "{text}"
    );
    assert!(
        text.contains("more than") && text.contains("8000"),
        "{text}"
    );
    assert!(
        text.contains("$0.0042") && text.contains("cache-read"),
        "{text}"
    );
}

#[test]
fn without_a_price_the_warning_still_names_the_tokens() {
    let info = InstructionsInfo {
        request_cost_usd: None,
        ..large()
    };
    let text = large_notice(&info, Path::new("/p")).expect("a warning");
    assert!(!text.contains('$'), "{text}");
}

#[test]
fn a_price_is_written_with_the_places_it_needs() {
    assert_eq!(usd(0.5), "$0.50");
    assert_eq!(usd(0.0042), "$0.0042");
    assert_eq!(usd(0.00001), "<$0.0001");
}

#[test]
fn a_project_is_told_once_and_the_telling_is_persisted() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state(dir.path());

    state.announce_instructions(with_claude());
    state.announce_instructions(with_claude());
    assert_eq!(notices(&state).len(), 1, "the second snapshot adds nothing");
    assert_eq!(state.instructions, with_claude(), "the latest info is kept");

    let delta = state.take_prefs_write().expect("a prefs write");
    state.prefs_outbox.post(delta);
    state.prefs_outbox.flush(&state.paths);
    let reopened = self::state(dir.path());
    assert_eq!(reopened.instruction_hints.len(), 1);
    let mut reopened = reopened;
    reopened.announce_instructions(with_claude());
    assert!(
        notices(&reopened).is_empty(),
        "a restart does not repeat it"
    );
}

#[test]
fn the_hint_and_the_warning_are_separate_notices() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state(dir.path());
    state.announce_instructions(with_claude());
    let both = InstructionsInfo {
        disabled: with_claude().disabled,
        ..large()
    };
    state.announce_instructions(both);
    assert_eq!(
        notices(&state).len(),
        2,
        "the warning is new, the hint is not"
    );
}

#[test]
fn the_shown_list_is_capped_and_forgets_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state(dir.path());
    for n in 0..(INSTRUCTION_HINTS_CAP + 5) {
        state.mark_instruction_hint("found", Path::new(&format!("/p{n}")));
    }
    assert_eq!(state.instruction_hints.len(), INSTRUCTION_HINTS_CAP);
    assert!(!state.instruction_hints.contains(&"found:/p0".to_string()));
    assert!(
        state.mark_instruction_hint("found", Path::new("/p0")),
        "forgotten: shown again"
    );
}

#[test]
fn a_hand_edited_hint_list_is_deduplicated_and_capped_on_load() {
    let loaded: Vec<String> = (0..(INSTRUCTION_HINTS_CAP + 10))
        .map(|n| format!("found:/p{n}"))
        .chain(["found:/p20".to_string()])
        .collect();
    let capped = capped_hints(loaded);
    assert_eq!(capped.len(), INSTRUCTION_HINTS_CAP);
    assert_eq!(capped.last().map(String::as_str), Some("found:/p73"));
}

#[test]
fn the_status_lists_files_with_tokens_and_what_is_left_out() {
    let mut info = large();
    info.disabled = with_claude().disabled;
    let text = instructions_status(&info, Path::new("/p"));
    assert!(
        text.contains("  AGENTS.md (4000 tokens, cut)")
            || text.contains("  AGENTS.md (4,000 tokens, cut)"),
        "{text}"
    );
    assert!(text.contains("/instructions enable CLAUDE.md"), "{text}");
    let none = instructions_status(&InstructionsInfo::default(), Path::new("/p"));
    assert!(none.contains("No instruction files"), "{none}");
}
