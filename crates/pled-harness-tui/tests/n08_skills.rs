use pled_harness_app::app::reply::handle_reply;
use pled_harness_render::RenderOptions;
use pled_harness_tui::commands::find_command;
use pled_harness_tui::state::AppState;
use pled_harness_tui::ui::menu::{self, MenuId, MenuStack, MenuUiState};
use pled_harness_types::{Config, PluginInfo, Reply, SkillInfo};
use ratatui::{Terminal, backend::TestBackend};

// A separate test process: the slash command registry is process-wide.
#[tokio::test]
async fn skills_menu_shows_the_session_instead_of_plugin_directories() {
    let mut state = AppState::new(Config::default(), "test".into(), 140, 32);
    let cache = tempfile::tempdir().unwrap();
    state.cache = pled_harness_app::cache::DiskCache::new(cache.path().to_owned());
    let stack = MenuStack::root(MenuId::Skills);
    let ui = MenuUiState::default();
    let skills = |skills| Reply::Skills {
        skills,
        warnings: vec![],
    };
    for reply in [
        skills(vec![SkillInfo {
            name: "project-review".into(),
            description: "Review this project".into(),
        }]),
        Reply::Plugins {
            plugins: vec![PluginInfo {
                name: "plugin-only".into(),
                skill_dirs: 3,
                ..Default::default()
            }],
        },
        Reply::McpServers { servers: vec![] },
    ] {
        handle_reply(Ok(reply), &mut state.core, None, &mut ());
    }
    let view = menu::view_for(&stack, &state, &ui);
    let mut terminal = Terminal::new(TestBackend::new(140, 32)).unwrap();
    let opts = RenderOptions::new(140, false);
    terminal
        .draw(|f| menu::draw(f, f.area(), &view, &ui, &opts))
        .unwrap();
    let screen: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(screen.contains("project-review") && screen.contains("Review this project"));
    assert!(!screen.contains("plugin-only"));
    // A built-in wins slash dispatch; it must not replace the skill's description.
    let shadowed = SkillInfo {
        name: "model".into(),
        description: "Local model guide".into(),
    };
    let spaced = SkillInfo {
        name: "two words".into(),
        description: "Not a slash command".into(),
    };
    handle_reply(
        Ok(skills(vec![shadowed, spaced])),
        &mut state.core,
        None,
        &mut (),
    );
    let view = menu::view_for(&stack, &state, &ui);
    assert_eq!(view.rows.len(), 2);
    assert_eq!(
        view.rows[0].detail().unwrap().lines,
        [menu::DetailLine::Text("Local model guide".into())]
    );
    assert!(view.rows[1].matches("two words"));
    assert!(find_command("two words").is_none());
    assert!(find_command("project-review").is_none());

    handle_reply(Ok(skills(vec![])), &mut state.core, None, &mut ());
    assert!(menu::view_for(&stack, &state, &ui).rows.is_empty());
}
