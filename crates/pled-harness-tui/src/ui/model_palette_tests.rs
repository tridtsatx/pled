use pled_harness_types::{
    AuthState, Effort, ModelFlags, ModelInfo, ModelKind, ModelRoute, ProviderAuthInfo,
};

use super::*;
use crate::ui::model_catalog::Flags;
use crate::ui::model_palette_rows::step_scope;

fn model(provider: &str, id: &str, name: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_string(),
        context_window: Some(200_000),
        supports_reasoning: true,
        ..Default::default()
    }
}

fn auth(id: &str, name: &str, state: AuthState) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_string(),
        display_name: name.to_string(),
        auth_kind: "oauth".to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    }
}

struct Fixture {
    models: Vec<ModelInfo>,
    flags: Flags,
    auth: Vec<ProviderAuthInfo>,
    recent: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            models: vec![
                model("claude", "sonnet", "Claude Sonnet 5.5"),
                model("claude", "opus", "Claude Opus 5.5"),
                model("bubna", "flash", "Gemini Flash"),
                model("stale", "old", "Stale Model"),
            ],
            flags: Flags::new(),
            auth: vec![
                auth("claude", "Claude", AuthState::Configured),
                auth(
                    "stale",
                    "Stale",
                    AuthState::NeedsAttention {
                        reason: "token expired".to_string(),
                    },
                ),
                auth("openrouter", "OpenRouter", AuthState::NotConfigured),
            ],
            recent: vec!["claude/opus".to_string()],
        }
    }

    fn src(&self) -> Sources<'_> {
        Sources {
            models: &self.models,
            flags: &self.flags,
            auth: &self.auth,
            recent: &self.recent,
            roles: (1, 7),
            zdr_only: false,
            strict_zdr: false,
        }
    }
}

/// One line per row: `-` the rule, `m` a model (`r` a recent one).
fn shape(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Separator => "-".to_string(),
            Row::Model { model, recent, .. } => {
                format!("{} {}", if *recent { "r" } else { "m" }, model.route)
            }
        })
        .collect()
}

fn shape_of(palette: &ModelPalette, fx: &Fixture) -> Vec<String> {
    shape(&palette.rows(&fx.src()))
}

fn with_scope(scope: Scope) -> ModelPalette {
    let mut palette = ModelPalette::default();
    palette.set_scope(scope);
    palette
}

/// All: the recent routes, a rule, then every signed-in provider's models in
/// provider order. Providers that need a sign-in list nothing.
#[test]
fn all_lists_recents_then_signed_in_providers() {
    let fx = Fixture::new();
    assert_eq!(
        shape_of(&ModelPalette::default(), &fx),
        vec!["r claude/opus", "-", "m bubna/flash", "m claude/sonnet",]
    );
}

/// A search ranks one list, recents and all, best match first.
#[test]
fn a_search_ranks_one_list() {
    let fx = Fixture::new();
    let mut palette = ModelPalette::default();
    palette.push_str("son");
    assert_eq!(shape_of(&palette, &fx), vec!["m claude/sonnet"]);
    palette.clear_query();
    palette.push_str("claude");
    assert_eq!(
        shape_of(&palette, &fx),
        vec!["m claude/opus", "m claude/sonnet"]
    );
}

#[test]
fn scopes_filter_the_list() {
    let mut fx = Fixture::new();
    fx.flags.insert(
        "claude/sonnet".to_string(),
        ModelFlags {
            zdr_capable: false,
            favorite: true,
        },
    );
    assert_eq!(
        shape_of(&with_scope(Scope::Favourites), &fx),
        vec!["m claude/sonnet"]
    );
    let provider = with_scope(Scope::Provider("claude".to_string()));
    let rows = provider.rows(&fx.src());
    // Favourites first inside a provider; names unqualified.
    assert_eq!(shape(&rows), vec!["m claude/sonnet", "m claude/opus"]);
    assert!(rows.iter().all(|row| matches!(
        row,
        Row::Model {
            qualified: false,
            ..
        }
    )));
    assert!(with_scope(Scope::Roles).rows(&fx.src()).is_empty());
    assert!(
        with_scope(Scope::Provider("openrouter".to_string()))
            .rows(&fx.src())
            .is_empty()
    );
}

/// The sidebar: Roles with its count, All models, Favourites, the signed-in
/// providers alphabetically, then the ones to sign in to. Counts follow the
/// query; a provider with no match is dim but stays.
#[test]
fn the_sidebar_lists_scopes_with_counts() {
    let fx = Fixture::new();
    let entries = |palette: &ModelPalette| -> Vec<String> {
        palette
            .catalog(&fx.src())
            .sidebar()
            .iter()
            .map(|row| match row {
                SideRow::Separator => "-".to_string(),
                SideRow::Entry(entry) => format!(
                    "{}{} {}{}",
                    if entry.signed_in { "" } else { "!" },
                    entry.label,
                    entry.annotation,
                    if entry.empty { " (dim)" } else { "" }
                ),
            })
            .collect()
    };
    assert_eq!(
        entries(&ModelPalette::default()),
        vec![
            "Roles 1/7",
            "All models 3",
            "Favourites 0",
            "-",
            "bubna 1",
            "claude 2",
            "-",
            "!openrouter  (dim)",
            "!stale  (dim)",
        ]
    );
    let mut searching = ModelPalette::default();
    searching.push_str("flash");
    let side = entries(&searching);
    assert!(side.contains(&"claude 0 (dim)".to_string()), "{side:?}");
    assert!(side.contains(&"bubna 1".to_string()), "{side:?}");
}

/// The sidebar steps clamp at both ends and skip the rules.
#[test]
fn scope_steps_clamp_and_skip_rules() {
    let fx = Fixture::new();
    let side = ModelPalette::default().catalog(&fx.src()).sidebar();
    assert_eq!(step_scope(&side, &Scope::Roles, -1), Scope::Roles);
    assert_eq!(
        step_scope(&side, &Scope::Favourites, 1),
        Scope::Provider("bubna".into())
    );
    assert_eq!(
        step_scope(&side, &Scope::Provider("claude".into()), 1),
        Scope::Provider("openrouter".into())
    );
    assert_eq!(
        step_scope(&side, &Scope::All, isize::MAX / 2),
        Scope::Provider("stale".into())
    );
    assert_eq!(
        step_scope(&side, &Scope::Provider("gone".into()), 0),
        Scope::All,
        "a scope the sidebar lost starts from All"
    );
}

/// The kind tab, the capability filter and ZDR narrow every scope.
#[test]
fn filters_narrow_the_list() {
    let mut fx = Fixture::new();
    fx.models.push(ModelInfo {
        kind: ModelKind::Image,
        supports_reasoning: false,
        ..model("bubna", "painter", "Painter")
    });
    fx.models[2].supports_vision = true;
    let mut palette = ModelPalette::default();
    palette.step_kind(3 - 1); // all → chat → image
    assert_eq!(palette.kind, Some(ModelKind::Image));
    assert_eq!(shape_of(&palette, &fx), vec!["m bubna/painter"]);
    let mut palette = ModelPalette::default();
    palette.cycle_capability();
    palette.cycle_capability();
    assert_eq!(shape_of(&palette, &fx), vec!["m bubna/flash"], "vision");
    fx.flags.insert(
        "claude/opus".to_string(),
        ModelFlags {
            zdr_capable: true,
            favorite: false,
        },
    );
    let zdr = ModelPalette::new(Effort::High, true, false, None);
    assert_eq!(shape_of(&zdr, &fx), vec!["r claude/opus"]);
}

#[test]
fn moving_skips_the_rule_and_clamps() {
    let fx = Fixture::new();
    let mut palette = ModelPalette::default();
    let rows = palette.rows(&fx.src());
    let at = |palette: &ModelPalette| {
        palette
            .selected(&rows)
            .and_then(Row::model)
            .map(|m| m.route.to_string())
    };
    assert_eq!(at(&palette).as_deref(), Some("claude/opus"));
    palette.move_by(1, &rows);
    assert_eq!(
        at(&palette).as_deref(),
        Some("bubna/flash"),
        "past the rule"
    );
    palette.move_by(10, &rows);
    assert_eq!(at(&palette).as_deref(), Some("claude/sonnet"));
    palette.move_by(-10, &rows);
    assert_eq!(at(&palette).as_deref(), Some("claude/opus"));
}

/// Rows rebuild when a list reply lands; the selection stays on its model.
#[test]
fn the_selection_stays_on_its_model_when_rows_rebuild() {
    let mut fx = Fixture::new();
    let mut palette = ModelPalette::default();
    let rows = palette.rows(&fx.src());
    palette.move_by(2, &rows);
    fx.models.insert(0, model("aaa", "first", "First"));
    let rows = palette.rows(&fx.src());
    assert_eq!(
        palette
            .selected(&rows)
            .and_then(Row::model)
            .map(|m| m.route.to_string()),
        Some("claude/sonnet".to_string())
    );
}

/// `/model` opens on the session route; `/login` on the first provider to
/// sign in to, once the auth list names one.
#[test]
fn anchors_land_on_the_route_or_the_first_sign_in() {
    let fx = Fixture::new();
    let palette = ModelPalette::new(
        Effort::High,
        false,
        false,
        Some(Anchor::Route(ModelRoute::new("claude", "sonnet"))),
    );
    let rows = palette.rows(&fx.src());
    assert_eq!(
        palette
            .selected(&rows)
            .and_then(Row::model)
            .map(|m| m.route.to_string()),
        Some("claude/sonnet".to_string())
    );
    let mut login = ModelPalette::new(Effort::High, false, false, Some(Anchor::FirstSignIn));
    assert_eq!(login.pane, Pane::Sidebar);
    let catalog = login.catalog(&fx.src());
    assert_eq!(
        login.shown_scope(&catalog),
        Scope::Provider("openrouter".into())
    );
    login.settle_scope(&fx.src());
    assert_eq!(login.scope, Scope::Provider("openrouter".into()));
}

/// Typing leaves a view without models for All and takes the list focus.
#[test]
fn typing_searches_from_any_view() {
    let mut palette = with_scope(Scope::Roles);
    palette.pane = Pane::Sidebar;
    palette.push_char('o');
    assert_eq!(palette.scope, Scope::All);
    assert_eq!(palette.pane, Pane::List);
    let mut provider = with_scope(Scope::Provider("claude".into()));
    provider.push_char('o');
    assert_eq!(
        provider.scope,
        Scope::Provider("claude".into()),
        "a provider stays"
    );
}

#[test]
fn a_search_with_no_match_in_its_scope_widens_to_all() {
    let fx = Fixture::new();
    let mut palette = with_scope(Scope::Provider("claude".into()));
    palette.push_str("flash");
    palette.widen_if_empty(&fx.src());
    assert_eq!(palette.scope, Scope::All);
    let mut nothing = with_scope(Scope::Provider("claude".into()));
    nothing.push_str("zzzz");
    nothing.widen_if_empty(&fx.src());
    assert_eq!(nothing.scope, Scope::Provider("claude".into()));
}

/// The window holds while the selection moves inside it and moves just
/// enough when it leaves.
#[test]
fn the_window_holds_inside_and_follows_outside() {
    let fx = Fixture::new();
    let rows = ModelPalette::default().rows(&fx.src());
    assert_eq!(ModelPalette::window_from(0, &rows, Some(1), 2), 0);
    assert_eq!(ModelPalette::window_from(0, &rows, Some(3), 2), 2);
    assert_eq!(ModelPalette::window_from(2, &rows, Some(0), 2), 0);
    assert_eq!(ModelPalette::window_from(9, &rows, None, 2), 2, "clamped");
}

/// The strip offers the session's level snapped onto the model's ladder and
/// walks only the levels it accepts; the thinking row is the session's only.
#[test]
fn the_strip_follows_the_models_ladder() {
    let mut narrow = model("p", "b", "B");
    narrow.supported_efforts = Some(vec![Effort::Low, Effort::High]);
    let roles = vec![Role::Session, Role::Compaction];
    let mut strip = Strip::new(&narrow, roles.clone(), Role::Session, Effort::Max);
    assert_eq!(strip.effort, Some(Effort::High));
    strip.switch_row();
    assert_eq!(strip.row, StripRow::Thinking);
    strip.step(true, Some(&narrow));
    assert_eq!(
        strip.effort,
        Some(Effort::Low),
        "wraps to the first accepted"
    );
    strip.switch_row();
    strip.step(true, Some(&narrow));
    assert_eq!(strip.role(), Role::Compaction);
    assert!(!strip.thinking_applies());
    strip.switch_row();
    assert_eq!(
        strip.row,
        StripRow::Role,
        "no thinking row for a config role"
    );

    let flat = ModelInfo {
        supports_reasoning: false,
        ..model("p", "flat", "Flat")
    };
    let strip = Strip::new(&flat, roles, Role::Session, Effort::High);
    assert_eq!(strip.effort, None);
    assert!(!strip.thinking_applies());
}
