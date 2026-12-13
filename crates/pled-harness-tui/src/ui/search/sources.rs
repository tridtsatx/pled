//! The candidates: every source the search covers, read off the live state
//! (spec §3). Each source is bounded — [`SOURCE_CAP`] on top of the caps the
//! state already keeps (500 touched files, the 50-session list) — and nothing
//! here touches the disk: user theme names arrive from the caller, read once
//! when the search opened.

use pled_harness_app::settings_catalog;
use pled_harness_config::registry;
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{ModelKind, SessionMeta};

use crate::binding::{Keymap, format_binding};
use crate::state::AppState;
use crate::state::session_list::plain_snippet;
use crate::ui::menu::{DetailLine, MenuRow, MenuUiState};
use crate::ui::overlays::{age_ago, short_path};

use super::{Hit, Target};

/// Most candidates one source contributes.
pub(super) const SOURCE_CAP: usize = 1000;

/// Every candidate, in category order (the rank tie-break keeps it).
pub(super) fn collect(state: &AppState, user_themes: &[String]) -> Vec<Hit> {
    let mut out = Vec::new();
    commands(&mut out);
    settings(state, &mut out);
    themes(state, user_themes, &mut out);
    models(state, &mut out);
    sessions(state, &mut out);
    files(state, &mut out);
    keys(state, &mut out);
    hub(state, &mut out);
    out
}

fn hit(target: Target, label: String, desc: String, head: String, detail: String) -> Hit {
    Hit {
        target,
        label,
        extra: None,
        desc,
        head,
        detail,
        highlights: Vec::new(),
        skip: 0,
    }
}

/// Every command the registry lists: static, plugin/MCP, prompt templates and
/// the session's skills. A static command runs (every one does something
/// useful bare — `/theme` opens the picker); any other with an argument hint
/// (a skill always has one) takes free-form input, so it lands in the prompt.
fn commands(out: &mut Vec<Hit>) {
    for cmd in crate::commands::all_commands().into_iter().take(SOURCE_CAP) {
        let builtin = crate::commands::COMMANDS.iter().any(|c| c.name == cmd.name);
        let insert = !builtin && !cmd.arg_hint.is_empty();
        let name = cmd.name.to_string();
        let detail = if insert {
            t!("tui-search-cmd-insert", name = &name, args = cmd.arg_hint)
        } else {
            t!("tui-search-cmd-run", help = &*cmd.help)
        };
        let label = format!("/{name}");
        let mut h = hit(
            Target::Command { name, insert },
            label.clone(),
            cmd.help.to_string(),
            label,
            detail,
        );
        h.skip = 1;
        out.push(h);
    }
}

/// Registry entries: `Section · value` as the description.
fn settings(state: &AppState, out: &mut Vec<Hit>) {
    for entry in registry::all_settings()
        .iter()
        .filter(|entry| entry.is_for_tui())
        .take(SOURCE_CAP)
    {
        let value = registry::read_value(&state.config, entry.dotted_key).unwrap_or_default();
        let section = capitalized(entry.section);
        let desc = if value.is_empty() {
            section
        } else {
            format!("{section} · {value}")
        };
        out.push(hit(
            Target::Setting(entry.dotted_key),
            settings_catalog::entry_label(entry),
            desc,
            entry.dotted_key.to_string(),
            settings_catalog::entry_description(entry),
        ));
    }
}

/// Built-in palettes (with their own description), then the user's theme
/// files; the active one is `current`.
fn themes(state: &AppState, user_themes: &[String], out: &mut Vec<Hit>) {
    let builtins = pled_harness_render::builtin_palettes()
        .iter()
        .map(|p| (p.name.as_str(), p.description.as_str()));
    let users = user_themes.iter().map(|name| (name.as_str(), ""));
    let mut seen: Vec<&str> = Vec::new();
    for (name, desc) in builtins.chain(users).take(SOURCE_CAP) {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let mut h = hit(
            Target::Theme(name.to_string()),
            name.to_string(),
            desc.to_string(),
            name.to_string(),
            t!("tui-search-theme-apply"),
        );
        if state.config.theme.name == name {
            h.extra = Some("current");
        }
        out.push(h);
    }
}

/// Chat models of the loaded catalog; the session's route is `current`.
fn models(state: &AppState, out: &mut Vec<Hit>) {
    let current = state.model();
    for model in state
        .models
        .iter()
        .filter(|m| m.kind == ModelKind::Chat)
        .take(SOURCE_CAP)
    {
        let route = model.route.to_string();
        let label = if model.display_name.is_empty() {
            route.clone()
        } else {
            model.display_name.clone()
        };
        let ctx = crate::ui::model_catalog::ctx_label(model.context_window);
        let mut h = hit(
            Target::Model(model.route.clone()),
            label,
            route.clone(),
            route,
            t!("tui-search-model-detail", ctx = ctx),
        );
        if current == Some(&model.route) {
            h.extra = Some("current");
        }
        out.push(h);
    }
}

/// The session list, most recently used first. A session the message
/// search found is listed once, by its excerpt (`message_hits`): one target,
/// one row.
fn sessions(state: &AppState, out: &mut Vec<Hit>) {
    let now = now_ms();
    let found = &state.session_list.search.hits;
    let mut sorted: Vec<&SessionMeta> = state
        .sessions
        .iter()
        .filter(|s| !found.iter().any(|h| h.meta.id == s.id))
        .collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.updated_at_ms));
    let current = state.meta.as_ref().map(|m| m.id.as_str());
    for s in sorted.into_iter().take(SOURCE_CAP) {
        let dir = s
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| s.cwd.to_string_lossy().into_owned());
        let place = match &s.git_branch {
            Some(branch) => format!("{} · {branch}", short_path(&s.cwd)),
            None => short_path(&s.cwd),
        };
        let mut h = hit(
            Target::Session(s.id.as_str().to_string()),
            s.title(),
            format!("{dir} · {}", age_ago(s.updated_at_ms, now)),
            s.id.as_str().to_string(),
            t!("tui-search-session-detail", place = place),
        );
        if current == Some(s.id.as_str()) {
            h.extra = Some("current");
        }
        out.push(h);
    }
    message_hits(state, now, out);
}

/// Sessions whose messages matched the query (`SearchSessions`, asked by
/// `ui::menu::sessions::wants` once the query is long enough). The excerpt is
/// the label, so the ranker scores the words that matched and highlights
/// them; the title moves to the description.
fn message_hits(state: &AppState, now: u64, out: &mut Vec<Hit>) {
    for found in state.session_list.search.hits.iter().take(SOURCE_CAP) {
        let s = &found.meta;
        out.push(hit(
            Target::Session(s.id.as_str().to_string()),
            plain_snippet(&found.snippet),
            format!("{} · {}", s.title(), age_ago(s.updated_at_ms, now)),
            s.title(),
            t!(
                "tui-search-session-message-detail",
                path = short_path(&s.cwd)
            ),
        ));
    }
}

/// Files the session touched (`state.files`, capped at 500) that the project
/// file index does not list — outside the cwd, ignored, or created after the
/// last walk — most recently touched first; paths under the cwd are shown
/// relative to it. The index's own paths are ranked straight from it
/// (`rank::rank`), never collected here: it holds up to 50k of them.
fn files(state: &AppState, out: &mut Vec<Hit>) {
    let cwd = state.cwd();
    let index = state.file_index.ready_for(&cwd);
    let mut rows: Vec<_> = state.files.rows.iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.last_ts_ms));
    for row in rows.into_iter().take(SOURCE_CAP) {
        let path = std::path::Path::new(&row.path)
            .strip_prefix(&cwd)
            .map(|rel| rel.to_string_lossy().into_owned())
            .unwrap_or_else(|_| row.path.clone());
        if index.is_some_and(|index| index.contains(&path)) {
            continue;
        }
        out.push(file_hit(path));
    }
}

/// One file row: Enter puts `@path ` into the prompt.
pub(super) fn file_hit(path: String) -> Hit {
    let detail = t!("tui-search-file-detail", path = &path);
    hit(
        Target::File(path.clone()),
        path.clone(),
        String::new(),
        path,
        detail,
    )
}

/// Every rebindable action with its live chords.
fn keys(state: &AppState, out: &mut Vec<Hit>) {
    for (name, action) in Keymap::action_names().iter().take(SOURCE_CAP) {
        let bindings = state.keymap.bindings_for(*action);
        let chords = if bindings.is_empty() {
            t!("tui-key-unbound")
        } else {
            bindings
                .iter()
                .map(format_binding)
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push(hit(
            Target::Key(name),
            action.description().to_string(),
            chords,
            name.to_string(),
            t!(
                "tui-search-key-detail",
                scope = crate::ui::menu::keys::scope_label(action.scope())
            ),
        ));
    }
}

/// The hub's sections, straight from the root menu's view so their live
/// summaries and actions stay the hub's own.
fn hub(state: &AppState, out: &mut Vec<Hit>) {
    let view = crate::ui::menu::root::view(state, &MenuUiState::default());
    for row in view.rows {
        match row {
            MenuRow::Submenu {
                label,
                right,
                target,
                ..
            } => out.push(hit(
                Target::Menu(target),
                label.clone(),
                right.unwrap_or_default(),
                label,
                t!("tui-search-menu-detail", title = target.localized_title()),
            )),
            MenuRow::Item {
                id,
                label,
                right,
                detail,
                ..
            } => {
                let text = detail
                    .lines
                    .iter()
                    .find_map(|line| match line {
                        DetailLine::Text(text) => Some(text.clone()),
                        DetailLine::Field { .. } | DetailLine::Code { .. } => None,
                    })
                    .unwrap_or_default();
                out.push(hit(
                    Target::HubRow(id.as_str().to_string()),
                    label.clone(),
                    right.unwrap_or_default(),
                    label,
                    text,
                ));
            }
            // The hub builds only the two kinds above.
            MenuRow::Section { .. }
            | MenuRow::Value { .. }
            | MenuRow::Toggle { .. }
            | MenuRow::Check { .. }
            | MenuRow::Rich { .. } => {}
        }
    }
}

fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
