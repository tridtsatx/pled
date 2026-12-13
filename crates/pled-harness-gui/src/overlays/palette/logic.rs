//! Pure category descriptors, item adapters, and fuzzy ranking logic for [`super::CommandPalette`].

use std::ops::Range;

use gpui::{AnyElement, Hsla, IntoElement as _, SharedString, px};
use pled_harness_i18n::{key, t};

use crate::format::{format_slash_description, gui_slash_command_meta};
use crate::icons::{
    command_icon, cpu_icon, file_text_icon, keyboard_icon, messages_icon, settings_icon,
    slash_icon, tool_icon,
};
use crate::theme::Theme;

use super::super::common::fuzzy_match_ranges;

/// Category of an item displayed in [`super::CommandPalette`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PaletteCategory {
    #[default]
    Action,
    SlashCommand,
    Skill,
    Setting,
    Model,
    Session,
    File,
    Key,
}

impl PaletteCategory {
    /// Canonical tab ordering.
    pub const ALL: [Self; 8] = [
        Self::Action,
        Self::SlashCommand,
        Self::Skill,
        Self::Setting,
        Self::Model,
        Self::Session,
        Self::File,
        Self::Key,
    ];

    /// Plural tab label shown in the category strip.
    pub fn label(self) -> String {
        pled_harness_i18n::tr(match self {
            Self::Action => key!("overlay-palette-category-actions"),
            Self::SlashCommand => key!("overlay-palette-category-commands"),
            Self::Skill => key!("overlay-palette-category-skills"),
            Self::Setting => key!("overlay-palette-category-settings"),
            Self::Model => key!("overlay-palette-category-models"),
            Self::Session => key!("overlay-palette-category-sessions"),
            Self::File => key!("overlay-palette-category-files"),
            Self::Key => key!("overlay-palette-category-keys"),
        })
    }

    /// Singular trailing badge shown when the row has no keychord.
    pub fn badge(self) -> String {
        pled_harness_i18n::tr(match self {
            Self::Action => key!("overlay-palette-badge-action"),
            Self::SlashCommand => key!("overlay-palette-badge-command"),
            Self::Skill => key!("overlay-palette-badge-skill"),
            Self::Setting => key!("overlay-palette-badge-setting"),
            Self::Model => key!("overlay-palette-badge-model"),
            Self::Session => key!("overlay-palette-badge-session"),
            Self::File => key!("overlay-palette-badge-file"),
            Self::Key => key!("overlay-palette-badge-key"),
        })
    }

    /// Whether titles in this category render in monospace.
    pub fn is_mono_title(self) -> bool {
        matches!(
            self,
            Self::SlashCommand | Self::Skill | Self::Model | Self::File
        )
    }

    pub(super) fn icon_color(self, theme: &Theme) -> Hsla {
        let _ = self;
        theme.fg_dim
    }

    pub(super) fn icon(self, theme: &Theme) -> AnyElement {
        let color = self.icon_color(theme);
        let size = px(15.0);
        match self {
            Self::Action => command_icon(color, size).into_any_element(),
            Self::SlashCommand => slash_icon(color, size).into_any_element(),
            Self::Skill => tool_icon(color, size).into_any_element(),
            Self::Setting => settings_icon(color, size).into_any_element(),
            Self::Model => cpu_icon(color, size).into_any_element(),
            Self::Session => messages_icon(color, size).into_any_element(),
            Self::File => file_text_icon(color, size).into_any_element(),
            Self::Key => keyboard_icon(color, size).into_any_element(),
        }
    }
}

/// Caller-supplied entry in [`super::CommandPalette`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteItem {
    pub id: SharedString,
    pub title: SharedString,
    pub category: PaletteCategory,
    pub keys: Vec<SharedString>,
    pub description: SharedString,
}

impl PaletteItem {
    /// Creates an item with `id`, `title`, and `category`.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        category: PaletteCategory,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            category,
            keys: Vec::new(),
            description: SharedString::default(),
        }
    }

    /// Attaches keybinding chord labels rendered on the right edge.
    pub fn keys<S: Into<SharedString>>(mut self, keys: impl IntoIterator<Item = S>) -> Self {
        self.keys = keys.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the secondary description shown after the title.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = description.into();
        self
    }

    /// Adapts a `pled_harness_app::commands::SlashCommand` into a [`PaletteItem`].
    pub fn from_slash_command(
        cmd: &pled_harness_app::commands::SlashCommand,
        is_skill: bool,
    ) -> Self {
        let category = if is_skill {
            PaletteCategory::Skill
        } else {
            PaletteCategory::SlashCommand
        };
        let description = format_slash_description(&cmd.name, &cmd.help, &cmd.arg_hint, is_skill);
        let keys = gui_slash_command_meta(&cmd.name)
            .map(|meta| {
                meta.keys
                    .iter()
                    .copied()
                    .map(SharedString::new_static)
                    .collect()
            })
            .unwrap_or_default();
        let name = &cmd.name;
        let slash_name = format!("/{name}");
        Self {
            id: SharedString::from(slash_name.clone()),
            title: SharedString::from(slash_name),
            category,
            keys,
            description: SharedString::from(description),
        }
    }
}

/// Builds [`PaletteItem`]s for all registered slash commands and skills in `pled_harness_app`.
pub fn slash_command_palette_items() -> Vec<PaletteItem> {
    pled_harness_app::commands::all_commands()
        .into_iter()
        .filter(|cmd| !gui_slash_command_meta(&cmd.name).is_some_and(|meta| meta.hidden))
        .map(|cmd| {
            let skill = pled_harness_app::commands::is_skill(&cmd.name);
            PaletteItem::from_slash_command(&cmd, skill)
        })
        .collect()
}

/// Ensures the `"Switch theme"` action is present in shell-supplied palette catalogs.
pub(super) fn ensure_theme_action(items: &mut Vec<PaletteItem>) {
    let has_shell_actions = items.iter().any(|item| item.id.starts_with("action:"));
    let has_theme_action = items
        .iter()
        .any(|item| item.id.as_ref() == "action:switch_theme");
    if has_shell_actions && !has_theme_action {
        let insert_at = items
            .iter()
            .position(|item| item.category != PaletteCategory::Action)
            .unwrap_or(items.len());
        items.insert(
            insert_at,
            PaletteItem::new(
                "action:switch_theme",
                t!("overlay-palette-action-switch-theme"),
                PaletteCategory::Action,
            )
            .description(t!("overlay-palette-action-switch-theme-desc")),
        );
    }
}

/// A matched entry referencing an index in the palette's item slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedPaletteItem {
    pub index: usize,
    pub score: i32,
    pub title_highlights: Vec<Range<usize>>,
}

/// Scores, filters, and sorts `items` for `query` and `active_category`.
///
/// Returns `(visible_rows, per_category_counts_across_all_categories)`.
pub fn rank_palette_items(
    items: &[PaletteItem],
    query: &str,
    active_category: Option<PaletteCategory>,
) -> (Vec<RankedPaletteItem>, Vec<(PaletteCategory, usize)>) {
    let trimmed = query.trim();
    let mut counts = [0usize; PaletteCategory::ALL.len()];
    let mut ranked = Vec::new();

    for (index, item) in items.iter().enumerate() {
        let Some((score, title_highlights)) = score_palette_item(item, trimmed) else {
            continue;
        };
        if let Some(slot) = category_slot(item.category) {
            counts[slot] += 1;
        }
        if active_category.is_none_or(|cat| cat == item.category) {
            ranked.push(RankedPaletteItem {
                index,
                score,
                title_highlights,
            });
        }
    }

    if !trimmed.is_empty() {
        ranked.sort_by_key(|a| std::cmp::Reverse(a.score));
    }

    let present_counts = PaletteCategory::ALL
        .iter()
        .enumerate()
        .filter_map(|(slot, &cat)| {
            let has_category = items.iter().any(|item| item.category == cat);
            has_category.then_some((cat, counts[slot]))
        })
        .collect();

    (ranked, present_counts)
}

fn category_slot(cat: PaletteCategory) -> Option<usize> {
    PaletteCategory::ALL.iter().position(|c| *c == cat)
}

fn score_palette_item(item: &PaletteItem, query: &str) -> Option<(i32, Vec<Range<usize>>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    if let Some((score, ranges)) = fuzzy_match_ranges(query, item.title.as_ref()) {
        return Some((score.saturating_mul(100).saturating_add(10_000), ranges));
    }
    if let Some((score, _)) = fuzzy_match_ranges(query, item.description.as_ref()) {
        return Some((score.saturating_mul(10).saturating_add(100), Vec::new()));
    }
    if let Some((score, _)) = fuzzy_match_ranges(query, &item.category.label()) {
        return Some((score, Vec::new()));
    }
    None
}

/// Moves the list selection by `delta` with wrapping for `+/-1` and clamping for page jumps.
pub fn step_palette_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    if delta == 1 {
        (current + 1) % len
    } else if delta == -1 {
        (current + len - 1) % len
    } else {
        let next = current as isize + delta;
        next.clamp(0, (len - 1) as isize) as usize
    }
}

/// Cycles `current` across `[None (All), available[0], available[1], ...]`.
pub fn cycle_palette_category(
    current: Option<PaletteCategory>,
    available: &[PaletteCategory],
    forward: bool,
) -> Option<PaletteCategory> {
    if available.is_empty() {
        return None;
    }
    let total = available.len() + 1;
    let cur_pos = match current {
        None => 0,
        Some(cat) => available
            .iter()
            .position(|c| *c == cat)
            .map_or(0, |ix| ix + 1),
    };
    let next_pos = if forward {
        (cur_pos + 1) % total
    } else {
        (cur_pos + total - 1) % total
    };
    if next_pos == 0 {
        None
    } else {
        Some(available[next_pos - 1])
    }
}
