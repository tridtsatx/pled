//! Ranking, highlights, caps, the empty-query list and the category filter.

use pled_harness_types::Config;

use super::rank::{PER_CATEGORY_CAP, empty, rank};
use super::*;
use crate::state::AppState;

fn cand(target: Target, label: &str) -> Hit {
    let skip = usize::from(matches!(target, Target::Command { .. }));
    Hit {
        target,
        label: label.to_string(),
        extra: None,
        desc: String::new(),
        head: String::new(),
        detail: String::new(),
        highlights: Vec::new(),
        skip,
    }
}

fn cmd(name: &str) -> Target {
    Target::Command {
        name: name.to_string(),
        insert: false,
    }
}

/// The mockup's sources plus a few that must not match `theme`.
fn candidates() -> Vec<Hit> {
    vec![
        cand(cmd("help"), "/help"),
        cand(cmd("theme"), "/theme"),
        cand(Target::Setting("ui.mouse"), "Mouse Support"),
        cand(Target::Setting("theme.name"), "Theme"),
        cand(Target::Setting("theme.follow"), "Theme follows terminal bg"),
        cand(Target::Theme("graphite".into()), "graphite"),
        cand(Target::Theme("titanium".into()), "titanium"),
        cand(Target::Theme("gruvbox-dark".into()), "gruvbox-dark"),
        cand(Target::Theme("pled-light".into()), "pled-light"),
        cand(
            Target::Model(pled_harness_types::ModelRoute::new("p", "sonnet")),
            "Claude Sonnet",
        ),
        cand(Target::Session("s1".into()), "swampy theme cleanup"),
        cand(
            Target::File("crates/pled-harness-render/src/theme.rs".into()),
            "crates/pled-harness-render/src/theme.rs",
        ),
        cand(
            Target::File("crates/pled-harness-render/src/theme_derive.rs".into()),
            "crates/pled-harness-render/src/theme_derive.rs",
        ),
        cand(Target::Key("theme_picker"), "Open theme picker"),
    ]
}

fn find<'a>(hits: &'a [Hit], label: &str) -> &'a Hit {
    hits.iter()
        .find(|h| h.label == label)
        .unwrap_or_else(|| panic!("{label} not in {hits:#?}"))
}

fn word_at(label: &str, word: &str) -> Vec<usize> {
    let at = label.to_lowercase().find(word).expect("word in label");
    (at..at + word.len()).collect()
}

#[test]
fn theme_lists_every_source_the_mockup_shows_with_true_counts() {
    let (hits, counts) = rank("theme", &candidates(), None);
    let labels: Vec<&str> = hits.iter().map(|h| h.label.as_str()).collect();
    for absent in ["/help", "Mouse Support", "Claude Sonnet"] {
        assert!(!labels.contains(&absent), "{absent} matched: {labels:?}");
    }
    assert_eq!(hits.len(), 11, "{labels:?}");
    let count = |c: Category| counts[c.index()];
    assert_eq!(count(Category::Command), 1);
    assert_eq!(count(Category::Setting), 2);
    assert_eq!(count(Category::Theme), 4);
    assert_eq!(count(Category::Model), 0);
    assert_eq!(count(Category::Session), 1);
    assert_eq!(count(Category::File), 2);
    assert_eq!(count(Category::Key), 1);
    // Equal word-start matches tie; the category order breaks the tie, so
    // the command leads like in the mockup.
    assert_eq!(labels[0], "/theme");
}

#[test]
fn highlights_mark_label_matches_only() {
    let (hits, _) = rank("theme", &candidates(), None);
    // The `/` is outside the matcher's view; the word after it lights up.
    assert_eq!(find(&hits, "/theme").highlights, vec![1, 2, 3, 4, 5]);
    assert_eq!(find(&hits, "Theme").highlights, vec![0, 1, 2, 3, 4]);
    for label in [
        "swampy theme cleanup",
        "crates/pled-harness-render/src/theme.rs",
        "Open theme picker",
    ] {
        assert_eq!(find(&hits, label).highlights, word_at(label, "theme"));
    }
    // Matched through the category word: listed, nothing highlighted.
    assert!(find(&hits, "graphite").highlights.is_empty());
    assert!(find(&hits, "pled-light").highlights.is_empty());
}

#[test]
fn fuzzy_queries_rank_the_tighter_match_first_and_highlight_its_letters() {
    let (hits, _) = rank("thm", &candidates(), None);
    let theme = find(&hits, "Theme");
    let picked: String = theme
        .highlights
        .iter()
        .map(|&i| theme.label.chars().nth(i).expect("index in label"))
        .collect();
    assert_eq!(picked.to_lowercase(), "thm");
    // A contiguous match beats one spread across a long path.
    let (hits, _) = rank("derive", &candidates(), None);
    assert_eq!(
        hits[0].label,
        "crates/pled-harness-render/src/theme_derive.rs"
    );
}

#[test]
fn the_category_word_matches_whole_never_in_part() {
    let theme = |q: &str| {
        let (hits, _) = rank(q, &candidates(), None);
        hits.iter().any(|h| h.label == "graphite")
    };
    // `s` used to match every row through `settings`, `themes`, `files`…
    let (hits, _) = rank("s", &candidates(), None);
    assert!(!hits.iter().any(|h| h.label == "graphite"), "{hits:#?}");
    assert!(!theme("them"), "a part of the word names nothing");
    assert!(!theme("th"), "nor do letters spread over label and word");
    assert!(theme("theme") && theme("Themes"));
    // One word per side: the category for one, the label for the other.
    let (hits, _) = rank("themes graph", &candidates(), None);
    let labels: Vec<&str> = hits.iter().map(|h| h.label.as_str()).collect();
    assert_eq!(labels, vec!["graphite"]);
    assert_eq!(hits[0].highlights, vec![0, 1, 2, 3, 4]);
}

#[test]
fn several_words_must_all_match() {
    let (hits, _) = rank("theme bg", &candidates(), None);
    let labels: Vec<&str> = hits.iter().map(|h| h.label.as_str()).collect();
    assert_eq!(labels, vec!["Theme follows terminal bg"]);
}

#[test]
fn each_category_is_capped_but_counted_in_full() {
    let many: Vec<Hit> = (0..PER_CATEGORY_CAP + 10)
        .map(|i| {
            let path = format!("src/mod{i}.rs");
            cand(Target::File(path.clone()), &path)
        })
        .chain(std::iter::once(cand(cmd("model"), "/model")))
        .collect();
    let (hits, counts) = rank("mod", &many, None);
    assert_eq!(counts[Category::File.index()], PER_CATEGORY_CAP + 10);
    let files = hits
        .iter()
        .filter(|h| h.target.category() == Category::File)
        .count();
    assert_eq!(files, PER_CATEGORY_CAP);
    // The cap on one category never costs another its hits.
    assert!(hits.iter().any(|h| h.label == "/model"));
}

#[test]
fn the_empty_query_lists_recents_then_the_hub() {
    let mut pool = candidates();
    pool.push(cand(
        Target::Menu(crate::ui::menu::MenuId::Plugins),
        "Plugins",
    ));
    pool.push(cand(Target::HubRow("theme".into()), "Theme"));
    let mut recents = Recents::default();
    recents.push(Target::HubRow("theme".into()));
    recents.push(Target::Setting("gone.away"));
    recents.push(Target::Theme("titanium".into()));
    let (hits, counts) = empty(&pool, &recents, None);
    let targets: Vec<&Target> = hits.iter().map(|h| &h.target).collect();
    // Most recent first; the vanished setting drops out; the hub row that is
    // already a recent is not listed twice.
    assert_eq!(
        targets,
        vec![
            &Target::Theme("titanium".into()),
            &Target::HubRow("theme".into()),
            &Target::Menu(crate::ui::menu::MenuId::Plugins),
        ]
    );
    assert_eq!(counts[Category::Menu.index()], 2);
    assert_eq!(counts[Category::Theme.index()], 1);
}

#[test]
fn recents_are_capped_and_deduplicated() {
    let mut recents = Recents::default();
    for i in 0..Recents::CAP + 3 {
        recents.push(Target::Theme(format!("t{i}")));
    }
    recents.push(Target::Theme(format!("t{}", Recents::CAP + 1)));
    let names: Vec<String> = recents
        .iter()
        .map(|t| match t {
            Target::Theme(n) => n.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names.len(), Recents::CAP);
    assert_eq!(names[0], format!("t{}", Recents::CAP + 1));
    assert_eq!(names[1], format!("t{}", Recents::CAP + 2));
}

#[test]
fn tab_cycles_the_categories_that_have_matches() {
    let (hits, _) = rank("theme", &candidates(), None);
    let mut search = SearchState::with_hits("theme", hits);
    assert_eq!(search.total(), 11);
    let mut seen = Vec::new();
    for _ in 0..7 {
        search.cycle_category(1);
        seen.push(search.category());
    }
    assert_eq!(
        seen,
        vec![
            Some(Category::Command),
            Some(Category::Setting),
            Some(Category::Theme),
            Some(Category::Session),
            Some(Category::File),
            Some(Category::Key),
            None,
        ]
    );
    // Backwards from `all` wraps to the last chip.
    search.cycle_category(-1);
    assert_eq!(search.category(), Some(Category::Key));
    search.cycle_category(-1);
    search.cycle_category(-1);
    assert_eq!(search.category(), Some(Category::Session));
    // The filter narrows the list and the result count, not the chips.
    search.cycle_category(-1);
    assert_eq!(search.category(), Some(Category::Theme));
    assert_eq!(search.visible_len(), 4);
    assert_eq!(search.total(), 4);
    assert_eq!(search.count(Category::Setting), 2);
    assert!(
        search
            .visible()
            .all(|h| h.target.category() == Category::Theme)
    );
}

#[test]
fn moving_clamps_and_the_window_follows() {
    let (hits, _) = rank("theme", &candidates(), None);
    let mut search = SearchState::with_hits("theme", hits);
    search.move_by(-1, 4);
    assert_eq!(search.selected(), 0);
    search.move_by(5, 4);
    assert_eq!((search.selected(), search.scroll()), (5, 2));
    search.move_by(99, 4);
    assert_eq!((search.selected(), search.scroll()), (10, 7));
    search.move_by(-9, 4);
    assert_eq!((search.selected(), search.scroll()), (1, 1));
}

fn state() -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 23);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    (state, dir)
}

#[test]
fn opening_shows_the_fourteen_hub_sections() {
    let (state, _dir) = state();
    let search = SearchState::open(&state);
    let labels: Vec<&str> = search.visible().map(|h| h.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "Settings",
            "Plugins",
            "MCP",
            "Skills",
            "Keybindings",
            "Theme",
            "Model",
            "Sessions",
            "Files",
            "Background",
            "Git",
            "Import",
            "Remote",
            "Help",
        ]
    );
    assert!(
        search
            .visible()
            .all(|h| h.target.category() == Category::Menu)
    );
}

#[test]
fn typing_matches_the_live_sources() {
    let (mut state, _dir) = state();
    state.config.theme.name = "nord".into();
    let mut search = SearchState::open(&state);
    for c in "theme".chars() {
        search.push(c, &state);
    }
    let targets: Vec<&Target> = search.visible().map(|h| &h.target).collect();
    assert!(targets.contains(&&cmd("theme")), "{targets:?}");
    assert!(
        targets.contains(&&Target::Setting("theme.name")),
        "{targets:?}"
    );
    assert!(
        targets.contains(&&Target::HubRow("theme".into())),
        "{targets:?}"
    );
    let nord = search
        .visible()
        .find(|h| h.target == Target::Theme("nord".into()))
        .expect("built-in theme listed");
    assert_eq!(nord.extra, Some("current"));
    // A setting's description is its section and live value.
    let name = search
        .visible()
        .find(|h| h.target == Target::Setting("theme.name"))
        .expect("theme.name");
    assert_eq!(name.desc, "Theme · nord");
    // ctrl+u's clear goes back to the hub.
    search.clear(&state);
    assert_eq!(search.visible_len(), 14);
    // Backspace re-ranks too.
    search.push_str("plug", &state);
    assert!(search.visible().any(|h| h.target == cmd("plugins")));
    search.pop(&state);
    assert_eq!(search.query(), "plu");
}

#[test]
fn every_live_source_is_described_like_the_mockup() {
    let (mut state, _dir) = state();
    state.cwd = std::path::PathBuf::from("/repo");
    let read = |path: &str| serde_json::json!({ "path": path });
    state
        .files
        .observe_tool_item("read", &read("/repo/src/a.rs"), 1);
    state
        .files
        .observe_tool_item("read", &read("/elsewhere/b.rs"), 2);
    state.sessions = vec![pled_harness_types::SessionMeta {
        name: Some("swampy theme cleanup".into()),
        git_branch: Some("dev".into()),
        updated_at_ms: pled_harness_types::time::now_ms(),
        effort: pled_harness_types::Effort::High,
        mode: pled_harness_types::Mode::Build,
        ..pled_harness_types::SessionMeta::new(
            pled_harness_types::SessionId::new("s1"),
            std::path::PathBuf::from("/home/u/codeapp"),
            pled_harness_types::ModelRoute::new("p", "a"),
        )
    }];
    state.models = vec![
        pled_harness_types::ModelInfo {
            route: pled_harness_types::ModelRoute::new("p", "chat"),
            display_name: "Chat Model".into(),
            context_window: Some(200_000),
            ..Default::default()
        },
        pled_harness_types::ModelInfo {
            route: pled_harness_types::ModelRoute::new("p", "embed"),
            display_name: "Embed Model".into(),
            kind: pled_harness_types::ModelKind::Embedding,
            ..Default::default()
        },
    ];
    let all = super::sources::collect(&state, &[]);
    let of =
        |c: Category| -> Vec<&Hit> { all.iter().filter(|h| h.target.category() == c).collect() };
    // Files: newest first, relative to the cwd when under it.
    let files: Vec<&str> = of(Category::File)
        .iter()
        .map(|h| h.label.as_str())
        .collect();
    assert_eq!(files, vec!["/elsewhere/b.rs", "src/a.rs"]);
    assert_eq!(
        of(Category::File)[1].target,
        Target::File("src/a.rs".into())
    );
    // Sessions: `dir · age`.
    let session = of(Category::Session)[0];
    assert_eq!(session.label, "swampy theme cleanup");
    assert_eq!(session.desc, "codeapp · just now");
    // Models: chat models only, the route as the description.
    let models: Vec<&str> = of(Category::Model)
        .iter()
        .map(|h| h.label.as_str())
        .collect();
    assert_eq!(models, vec!["Chat Model"]);
    assert_eq!(of(Category::Model)[0].desc, "p/chat");
    // Keys: the action's description and its live chords.
    let menu = of(Category::Key)
        .into_iter()
        .find(|h| h.target == Target::Key("menu"))
        .expect("the menu action");
    assert_eq!(menu.label, "Open the search");
    assert!(menu.desc.contains("ctrl+,"), "{}", menu.desc);
    // Commands carry their `/`, which the matcher skips.
    let theme = of(Category::Command)
        .into_iter()
        .find(|h| h.label == "/theme")
        .expect("/theme");
    assert_eq!(theme.skip, 1);
    assert_eq!(theme.desc, "switch color theme");
}
