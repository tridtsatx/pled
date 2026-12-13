use super::*;

fn sample_items() -> Vec<PaletteItem> {
    vec![
        PaletteItem::new("act:new", "New session", PaletteCategory::Action)
            .keys(["Ctrl", "N"])
            .description("Start an empty session"),
        PaletteItem::new("act:diff", "Review changes", PaletteCategory::Action)
            .keys(["Ctrl", "Alt", "R"])
            .description("Session diff and checkpoints"),
        PaletteItem::new("cmd:compact", "/compact", PaletteCategory::SlashCommand)
            .description("Summarise older turns now"),
        PaletteItem::new("cmd:model", "/model", PaletteCategory::SlashCommand)
            .description("Switch session model"),
        PaletteItem::new("skill:release", "/release", PaletteCategory::Skill)
            .description("Prepare and verify release"),
        PaletteItem::new("skill:mockup", "/tui-mockups", PaletteCategory::Skill)
            .description("Build mockup layout"),
    ]
}

#[test]
fn empty_query_preserves_order_and_computes_category_counts() {
    let items = sample_items();
    let (ranked, counts) = rank_palette_items(&items, "", None);
    assert_eq!(ranked.len(), 6);
    assert_eq!(
        ranked.iter().map(|r| r.index).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5]
    );
    assert!(ranked.iter().all(|r| r.title_highlights.is_empty()));
    assert_eq!(
        counts,
        vec![
            (PaletteCategory::Action, 2),
            (PaletteCategory::SlashCommand, 2),
            (PaletteCategory::Skill, 2),
        ]
    );
}

#[test]
fn fuzzy_ranking_prefers_title_matches_and_collects_highlights() {
    let items = sample_items();
    let (ranked, counts) = rank_palette_items(&items, "comp", None);
    assert!(!ranked.is_empty());
    assert_eq!(items[ranked[0].index].id.as_ref(), "cmd:compact");
    assert!(!ranked[0].title_highlights.is_empty());
    assert_eq!(
        counts,
        vec![
            (PaletteCategory::Action, 0),
            (PaletteCategory::SlashCommand, 1),
            (PaletteCategory::Skill, 0),
        ]
    );
}

#[test]
fn category_filter_narrows_visible_rows_while_preserving_all_tab_counts() {
    let items = sample_items();
    let (ranked, counts) = rank_palette_items(&items, "re", Some(PaletteCategory::Skill));
    assert_eq!(ranked.len(), 1);
    assert_eq!(items[ranked[0].index].id.as_ref(), "skill:release");
    // Category tab badges still show matches in Action ("Review changes" title + "Start an empty session" description) and Skill ("/release").
    assert!(counts.contains(&(PaletteCategory::Action, 2)));
    assert!(counts.contains(&(PaletteCategory::Skill, 1)));
}

#[test]
fn category_name_query_matches_items_in_that_category() {
    let items = sample_items();
    let (ranked, _) = rank_palette_items(&items, "skill", None);
    assert_eq!(ranked.len(), 2);
    assert!(
        ranked
            .iter()
            .all(|r| items[r.index].category == PaletteCategory::Skill)
    );
}

#[test]
fn step_and_cycle_helpers_wrap_cleanly() {
    assert_eq!(step_palette_selection(0, 0, 1), 0);
    assert_eq!(step_palette_selection(0, 4, -1), 3);
    assert_eq!(step_palette_selection(3, 4, 1), 0);
    assert_eq!(step_palette_selection(1, 4, 8), 3);
    assert_eq!(step_palette_selection(1, 4, -8), 0);

    let cats = [
        PaletteCategory::Action,
        PaletteCategory::SlashCommand,
        PaletteCategory::Skill,
    ];
    assert_eq!(
        cycle_palette_category(None, &cats, true),
        Some(PaletteCategory::Action)
    );
    assert_eq!(
        cycle_palette_category(Some(PaletteCategory::Skill), &cats, true),
        None
    );
    assert_eq!(
        cycle_palette_category(None, &cats, false),
        Some(PaletteCategory::Skill)
    );
    assert_eq!(cycle_palette_category(None, &[], true), None);
}

#[test]
fn slash_palette_uses_gui_descriptions_and_hides_tui_menu() {
    let items = slash_command_palette_items();
    assert!(!items.iter().any(|i| i.id.as_ref() == "/menu"));
    assert!(items.iter().all(|i| !i.description.as_ref().contains('—')));
    let model = items
        .iter()
        .find(|i| i.id.as_ref() == "/model")
        .expect("/model command");
    assert_eq!(
        model.description.as_ref(),
        "Switch the model for this session"
    );
    assert_eq!(model.keys, vec!["Alt", "M"]);
}

#[test]
fn switch_theme_action_matches_theme_query() {
    let mut items = vec![
        PaletteItem::new(
            "action:model_picker",
            "Choose model",
            PaletteCategory::Action,
        )
        .description("Switch session model or reasoning effort"),
    ];
    logic::ensure_theme_action(&mut items);
    let (ranked, _) = rank_palette_items(&items, "theme", None);
    assert_eq!(items[ranked[0].index].id.as_ref(), "action:switch_theme");
}
