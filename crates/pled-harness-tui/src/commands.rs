//! Slash commands typed in the prompt.
//!
//! Shared registry, templates, export, copy, model resolution and command
//! dispatch live in `pled_harness_app::commands`. This module wraps
//! [`pled_harness_app::commands::execute`] and translates [`UiCommand`] effects into
//! TUI overlays, theme updates and `$EDITOR` invocations.

use pled_harness_app::commands::{CommandEffect, MenuTarget, UiCommand};
use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;

use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};

pub use pled_harness_app::commands::{
    COMMANDS, SlashCommand, all_commands, clear_dynamic_commands, dynamic_commands, find_command,
    matching, rebuild_dynamic_commands, register_mcp_prompt, register_mcp_servers,
    register_plugin_command, register_plugins, register_skills, restore_dynamic_commands,
    templates,
};

/// Check if a command name is a registered plugin command.
pub fn is_plugin_command(state: &AppState, name: &str) -> bool {
    pled_harness_app::commands::is_plugin_command(&state.core, name)
}

/// Execute a submitted `/command args` line.
pub fn execute(state: &mut AppState, line: &str) -> Vec<Action> {
    let effects = pled_harness_app::commands::execute(&mut state.core, line);
    let mut actions = Vec::new();
    for effect in effects {
        match effect {
            CommandEffect::Action(action) => actions.push(action),
            CommandEffect::Ui(ui) => match ui {
                UiCommand::LoginPicker => {
                    log::debug!("open overlay: model palette (login)");
                    actions.extend(crate::keys_palette::open(
                        state,
                        crate::keys_palette::Opening::Login,
                    ));
                }
                UiCommand::ModelPicker { query } => {
                    let acts = open_model_picker(state);
                    if let Some(q) = query
                        && let Focus::Overlay(Overlay::ModelPalette { palette }) = &mut state.focus
                    {
                        palette.push_str(&q);
                    }
                    actions.extend(acts);
                }
                UiCommand::EffortPicker { current_index } => {
                    log::debug!("open overlay: EffortPicker");
                    state.focus = Focus::Overlay(Overlay::EffortPicker {
                        index: current_index,
                    });
                    state.dirty = true;
                }
                UiCommand::ModePicker { current_index } => {
                    log::debug!("open overlay: ModePicker");
                    state.focus = Focus::Overlay(Overlay::ModePicker {
                        index: current_index,
                    });
                    state.dirty = true;
                }
                UiCommand::ThemePicker => {
                    actions.extend(open_theme_picker(state));
                }
                UiCommand::SetTheme(arg) => {
                    apply_theme_command(state, arg);
                }
                UiCommand::OpenMenu(target) => {
                    let (id, discover) = match target {
                        MenuTarget::Root => (crate::ui::menu::MenuId::Root, false),
                        MenuTarget::Sessions => (crate::ui::menu::MenuId::Sessions, false),
                        MenuTarget::Mcp => (crate::ui::menu::MenuId::Mcp, false),
                        MenuTarget::Plugins { discover } => {
                            (crate::ui::menu::MenuId::Plugins, discover)
                        }
                        MenuTarget::Keys => (crate::ui::menu::MenuId::Keys, false),
                        MenuTarget::Import => (crate::ui::menu::MenuId::Import, false),
                        MenuTarget::Help => (crate::ui::menu::MenuId::Help, false),
                    };
                    let acts = crate::keys_menu::open(state, id);
                    if discover && let Focus::Overlay(Overlay::Menu { ui, .. }) = &mut state.focus {
                        ui.tab = crate::ui::menu::plugins::TAB_DISCOVER;
                    }
                    actions.extend(acts);
                }
                UiCommand::EnableInstructions { files, foreign } => {
                    actions.extend(enable_instructions(state, &files, foreign));
                }
                UiCommand::OpenSettings => {
                    log::debug!("open overlay: settings");
                    crate::ui::settings_ui::open(state);
                }
                UiCommand::OpenEditor => {
                    crate::editor::open_editor(state);
                }
                UiCommand::OpenRemote => {
                    // The offer comes back as a reply and prints itself into the transcript.
                    // With remote control off it is switched on first, and the offer opens
                    // once the relay link is up.
                    state.core.remote_announce = true;
                    state.core.remote_pair = pled_harness_app::state::PairWait::Asked;
                    actions.extend(
                        state
                            .core
                            .drive_remote_pairing()
                            .into_iter()
                            .map(Action::Send),
                    );
                }
                UiCommand::OpenAnalyze => {
                    state.open_analyze();
                }
                UiCommand::SessionLeft => {
                    state.reset_tui_session_state();
                }
            },
        }
    }
    actions
}

/// `/instructions enable`: the files (and foreign formats) go through the settings write
/// path, so the config file, the live config and the registry rules stay in step.
fn enable_instructions(state: &mut AppState, files: &[String], foreign: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    let writes =
        pled_harness_app::commands::instructions::enable_writes(&state.config, files, foreign);
    for (key, value) in writes {
        actions.extend(crate::ui::settings_ui::apply_value(state, key, value));
    }
    state.push_toast(
        ToastLevel::Success,
        t!(
            "app-cmd-instructions-saved",
            targets = pled_harness_app::commands::instructions::enabled_summary(files, foreign)
        ),
        None,
        std::time::Instant::now(),
    );
    actions
}

fn apply_theme_command(state: &mut AppState, arg: String) {
    let truecolor = state.truecolor;
    if pled_harness_render::find_builtin(&arg).is_none()
        && !pled_harness_config::user_theme_names(&state.paths).contains(&arg)
    {
        // `load_theme` would quietly fall back to the default, and the
        // typo would be saved as the configured theme.
        state.push_notice_with_level(ToastLevel::Warn, t!("tui-cmd-unknown-theme", name = &arg));
        return;
    }
    let theme_cfg = pled_harness_types::ThemeConfig {
        name: arg.clone(),
        overrides: state.config.theme.overrides.clone(),
    };
    let (palette, warnings) = pled_harness_config::load_theme(&state.paths, &theme_cfg);
    state.theme = pled_harness_render::Theme::from_palette(&palette, truecolor);
    state.config.theme.name = arg.clone();
    state.sync_render_context();
    if let Err(e) = pled_harness_config::update_config_value(
        &state.paths,
        "theme.name",
        pled_harness_config::toml::Value::String(arg.clone()),
    ) {
        log::warn!("failed to update config value 'theme.name': {e}");
    }
    for warning in warnings {
        state.push_notice_with_level(ToastLevel::Warn, warning.to_string());
    }
    state.push_notice_with_level(ToastLevel::Success, t!("tui-cmd-theme-set", name = &arg));
}

/// `/model` with no argument, and the hub's model row: the central model
/// palette, landing on the session's route.
pub fn open_model_picker(state: &mut AppState) -> Vec<Action> {
    log::debug!("open overlay: model palette");
    crate::keys_palette::open(state, crate::keys_palette::Opening::Model)
}

/// `/theme` with no argument — the bottom picker, pre-selected on the active
/// theme. Also the hub's `Theme` row (`ui/menu/root.rs`).
pub fn open_theme_picker(state: &mut AppState) -> Vec<Action> {
    log::debug!("open overlay: ThemePicker");
    let user_themes = pled_harness_config::user_theme_names(&state.paths);
    let builtins = pled_harness_render::builtin_palettes();
    let current_name = state.config.theme.name.clone();
    // An alias (`pled-dark`) marks the palette it stands for.
    let current = pled_harness_render::find_builtin(&current_name);
    let index = builtins
        .iter()
        .position(|p| current.is_some_and(|c| c.name == p.name))
        .or_else(|| {
            user_themes
                .iter()
                .position(|u| u == &current_name)
                .map(|i| builtins.len() + i)
        })
        .unwrap_or(0);

    state.focus = Focus::Overlay(Overlay::ThemePicker {
        index,
        original_theme: Box::new(state.theme.clone()),
        original_name: current_name,
        step: crate::state::ThemePickerStep::SelectTheme,
        user_themes,
    });
    state.dirty = true;
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_commands_arg_hints() {
        let login = COMMANDS.iter().find(|c| c.name == "login").unwrap();
        assert_eq!(login.arg_hint, "[provider]");

        let effort = COMMANDS.iter().find(|c| c.name == "effort").unwrap();
        assert_eq!(effort.arg_hint, "[low|medium|high|xhigh|max]");

        let mode = COMMANDS.iter().find(|c| c.name == "mode").unwrap();
        assert_eq!(mode.arg_hint, "[build|auto|plan|bypass]");

        let model = COMMANDS.iter().find(|c| c.name == "model").unwrap();
        assert_eq!(model.arg_hint, "[provider/model]");

        let export = COMMANDS.iter().find(|c| c.name == "export").unwrap();
        assert_eq!(export.arg_hint, "[path]");

        let config = COMMANDS.iter().find(|c| c.name == "config").unwrap();
        assert_eq!(config.arg_hint, "");

        let mcp = COMMANDS.iter().find(|c| c.name == "mcp").unwrap();
        assert_eq!(mcp.arg_hint, "");

        let plugins = COMMANDS.iter().find(|c| c.name == "plugins").unwrap();
        assert_eq!(plugins.arg_hint, "");

        let keys = COMMANDS.iter().find(|c| c.name == "keys").unwrap();
        assert_eq!(keys.arg_hint, "");

        let editor = COMMANDS.iter().find(|c| c.name == "editor").unwrap();
        assert_eq!(editor.arg_hint, "");

        let import = COMMANDS.iter().find(|c| c.name == "import").unwrap();
        assert_eq!(import.arg_hint, "");

        let theme = COMMANDS.iter().find(|c| c.name == "theme").unwrap();
        assert_eq!(theme.arg_hint, "[name]");
    }
}
