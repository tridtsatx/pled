//! Built-in color palettes. `graphite` (the default) and `titanium` spell out
//! every role, backgrounds included, so nothing about them is derived; the
//! older palettes leave the backgrounds to `theme_derive`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

/// Serializable color palette. Role names match `Theme` fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub name: String,
    pub light: bool,
    /// One short line on the palette's character (`neutral dark, amber
    /// accent`) for the pickers and the search; empty when a theme file
    /// gives none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub colors: BTreeMap<String, String>,
}

fn make_palette(name: &str, light: bool, description: &str, colors: &[(&str, &str)]) -> Palette {
    let mut map = BTreeMap::new();
    for (k, v) in colors {
        map.insert((*k).to_string(), (*v).to_string());
    }
    Palette {
        name: name.to_string(),
        light,
        description: description.to_string(),
        colors: map,
    }
}

/// Retired names that still resolve, so a config written before the rename
/// keeps its look: `pled-dark` was the olive palette graphite replaced.
const ALIASES: &[(&str, &str)] = &[("pled-dark", "graphite")];

fn init_builtin_palettes() -> Vec<Palette> {
    vec![
        make_palette(
            "graphite",
            false,
            "neutral dark, amber accent",
            &[
                ("fg", "#cdd1d8"),
                ("bold", "#eef0f3"),
                ("dim", "#7c818b"),
                ("faint", "#3a3f47"),
                ("accent", "#e3a857"),
                ("green", "#98c379"),
                ("cyan", "#6bb5d8"),
                ("red", "#e46c6c"),
                ("violet", "#ab9df2"),
                ("yellow", "#f0c761"),
                ("selected_bg", "#222731"),
                ("surface", "#14171c"),
                ("panel", "#0e1014"),
                ("border", "#424852"),
                ("tool_success_bg", "#111418"),
                ("tool_pending_bg", "#17150f"),
                ("tool_error_bg", "#1c1214"),
                ("user_bar", "#6bb5d8"),
                ("diff_added_bg", "#132317"),
                ("diff_removed_bg", "#2a1417"),
                ("on_accent", "#14110b"),
                ("bash_command", "#6bb5d8"),
                ("bash_flag", "#ab9df2"),
                ("bash_string", "#98c379"),
                ("bash_operator", "#e3a857"),
                ("bash_variable", "#f0c761"),
                ("bash_arg", "#cdd1d8"),
            ],
        ),
        make_palette(
            "titanium",
            false,
            "cool dark, blue accent",
            &[
                ("fg", "#d5dae2"),
                ("bold", "#f3f6fa"),
                ("dim", "#6b7280"),
                ("faint", "#2a3038"),
                ("accent", "#33b5ff"),
                ("green", "#2fdc8f"),
                ("cyan", "#5cc8e8"),
                ("red", "#ff5468"),
                ("violet", "#a78bfa"),
                ("yellow", "#ffb347"),
                ("selected_bg", "#0f3a52"),
                ("surface", "#0f1216"),
                ("panel", "#0a0c0f"),
                ("border", "#3a4350"),
                ("tool_success_bg", "#0d1014"),
                ("tool_pending_bg", "#0e141b"),
                ("tool_error_bg", "#1a0f10"),
                ("user_bar", "#33b5ff"),
                ("diff_added_bg", "#0d2a1d"),
                ("diff_removed_bg", "#2e1116"),
                ("on_accent", "#001520"),
                ("bash_command", "#5cc8e8"),
                ("bash_flag", "#a78bfa"),
                ("bash_string", "#2fdc8f"),
                ("bash_operator", "#33b5ff"),
                ("bash_variable", "#ffb347"),
                ("bash_arg", "#d5dae2"),
            ],
        ),
        make_palette(
            "pled-light",
            true,
            "light, amber accent",
            &[
                ("fg", "#2e3440"),
                ("dim", "#616e88"),
                ("faint", "#9aa5b5"),
                ("accent", "#b45309"),
                ("green", "#2f855a"),
                ("cyan", "#0e7490"),
                ("red", "#c53030"),
                ("violet", "#6b46c1"),
                ("yellow", "#b7791f"),
                ("bold", "#1a202c"),
                ("selected_bg", "#e2e8f0"),
                ("user_bar", "#0e7490"),
                ("bash_command", "#0e7490"),
                ("bash_flag", "#6b46c1"),
                ("bash_string", "#2f855a"),
                ("bash_operator", "#b45309"),
                ("bash_variable", "#b7791f"),
                ("bash_arg", "#2e3440"),
            ],
        ),
        make_palette(
            "gruvbox-dark",
            false,
            "warm retro dark, orange accent",
            &[
                ("fg", "#ebdbb2"),
                ("dim", "#928374"),
                ("faint", "#504945"),
                ("accent", "#fe8019"),
                ("green", "#b8bb26"),
                ("cyan", "#8ec07c"),
                ("red", "#fb4934"),
                ("violet", "#d3869b"),
                ("yellow", "#fabd2f"),
                ("bold", "#fbf1c7"),
                ("selected_bg", "#3c3836"),
                ("user_bar", "#8ec07c"),
                ("bash_command", "#8ec07c"),
                ("bash_flag", "#d3869b"),
                ("bash_string", "#b8bb26"),
                ("bash_operator", "#fe8019"),
                ("bash_variable", "#fabd2f"),
                ("bash_arg", "#ebdbb2"),
            ],
        ),
        make_palette(
            "nord",
            false,
            "arctic dark, frost accent",
            &[
                ("fg", "#eceff4"),
                ("dim", "#d8dee9"),
                ("faint", "#4c566a"),
                ("accent", "#88c0d0"),
                ("green", "#a3be8c"),
                ("cyan", "#8fbcbb"),
                ("red", "#bf616a"),
                ("violet", "#b48ead"),
                ("yellow", "#ebcb8b"),
                ("bold", "#eceff4"),
                ("selected_bg", "#3b4252"),
                ("user_bar", "#81a1c1"),
                ("bash_command", "#88c0d0"),
                ("bash_flag", "#b48ead"),
                ("bash_string", "#a3be8c"),
                ("bash_operator", "#ebcb8b"),
                ("bash_variable", "#81a1c1"),
                ("bash_arg", "#eceff4"),
            ],
        ),
    ]
}

/// The built-in palettes, the default (`graphite`) first. Aliases are not
/// listed: a picker shows each palette once.
pub fn builtin_palettes() -> &'static [Palette] {
    static PALETTES: LazyLock<Vec<Palette>> = LazyLock::new(init_builtin_palettes);
    &PALETTES
}

/// The built-in palette `name` stands for, aliases resolved.
pub fn find_builtin(name: &str) -> Option<&'static Palette> {
    let name = ALIASES
        .iter()
        .find_map(|(alias, target)| (*alias == name).then_some(*target))
        .unwrap_or(name);
    builtin_palettes().iter().find(|p| p.name == name)
}

/// The default palette, `graphite`.
pub fn default_palette() -> &'static Palette {
    // The list is a literal built above and never empty.
    &builtin_palettes()[0]
}
