//! Pure selection context model, menu item builder, and keyboard navigation for [`super::SelectionMenu`].

use gpui::{Bounds, Keystroke, Pixels, Point, SharedString, Size, px};
use pled_harness_i18n::key;

use crate::markdown::SelectionContextMenuEvent;

/// Actions emitted by [`super::SelectionMenu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionAction {
    Copy,
    CopyMarkdown,
    Quote,
    Ask,
    Explain,
    SearchProject,
}

impl SelectionAction {
    /// Menu items in display order.
    pub const ALL: [Self; 6] = [
        Self::Copy,
        Self::CopyMarkdown,
        Self::Quote,
        Self::Ask,
        Self::Explain,
        Self::SearchProject,
    ];

    /// Display label rendered in the context menu row.
    pub fn label(self) -> String {
        pled_harness_i18n::tr(match self {
            Self::Copy => key!("overlay-context-menu-copy"),
            Self::CopyMarkdown => key!("overlay-context-menu-copy-markdown"),
            Self::Quote => key!("overlay-context-menu-quote"),
            Self::Ask => key!("overlay-context-menu-ask"),
            Self::Explain => key!("overlay-context-menu-explain"),
            Self::SearchProject => key!("overlay-context-menu-search-project"),
        })
    }

    /// Optional keyboard shortcut hint aligned on the right edge.
    pub fn shortcut_hint(self) -> Option<&'static str> {
        match self {
            Self::Copy => Some("Ctrl+C"),
            Self::CopyMarkdown => Some("Ctrl+Shift+C"),
            Self::Quote | Self::Ask | Self::Explain | Self::SearchProject => None,
        }
    }

    /// Whether a hairline separator precedes this action.
    pub fn separator_before(self) -> bool {
        matches!(self, Self::Quote | Self::SearchProject)
    }
}

/// Selected plain text and markdown payload attached to [`super::SelectionMenu`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionContext {
    pub text: String,
    pub markdown: String,
}

impl SelectionContext {
    /// Creates a selection context carrying both plain text and balanced markdown.
    pub fn new(text: impl Into<String>, markdown: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            markdown: markdown.into(),
        }
    }

    /// Creates a plain-text selection context (leaving `markdown` empty).
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            markdown: String::new(),
        }
    }

    /// Formats `text` as a markdown blockquote (`> ...`) suitable for quoting in the composer.
    pub fn format_quote(&self) -> String {
        quote_lines(&self.text)
    }

    /// Formats an `"Ask about this"` composer seed from the selection.
    pub fn format_ask_prompt(&self) -> String {
        let quoted = quote_lines(&self.text);
        if quoted.is_empty() {
            String::new()
        } else {
            format!("{quoted}\n\n")
        }
    }

    /// Formats an `"Explain"` prompt from the selection.
    pub fn format_explain_prompt(&self) -> String {
        let quoted = quote_lines(&self.text);
        if quoted.is_empty() {
            String::new()
        } else {
            format!("Explain this:\n{quoted}")
        }
    }

    /// Normalizes a concise single-line project search query from the selection.
    pub fn search_query(&self) -> String {
        let single_line = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if single_line.chars().count() <= 80 {
            single_line
        } else {
            single_line.chars().take(80).collect()
        }
    }
}

impl From<&SelectionContextMenuEvent> for SelectionContext {
    fn from(event: &SelectionContextMenuEvent) -> Self {
        Self {
            text: event.text.clone(),
            markdown: event.markdown.clone(),
        }
    }
}

fn quote_lines(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Anchor location for [`super::SelectionMenu`] in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuAnchor {
    /// Pointer right-click coordinates.
    Point(Point<Pixels>),
    /// Selection bounding rectangle (for `Menu` key / `Shift+F10`).
    Bounds(Bounds<Pixels>),
}

impl MenuAnchor {
    pub fn to_bounds_and_offset(self) -> (Bounds<Pixels>, Pixels) {
        match self {
            Self::Point(pos) => (Bounds::new(pos, Size::default()), px(0.0)),
            Self::Bounds(bounds) => (bounds, px(4.0)),
        }
    }
}

impl From<Point<Pixels>> for MenuAnchor {
    fn from(point: Point<Pixels>) -> Self {
        Self::Point(point)
    }
}

impl From<Bounds<Pixels>> for MenuAnchor {
    fn from(bounds: Bounds<Pixels>) -> Self {
        Self::Bounds(bounds)
    }
}

/// Pure descriptor of one context-menu entry. `A` is the menu's action type
/// ([`SelectionAction`] for the text menu).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItemSpec<A = SelectionAction> {
    pub action: A,
    pub label: SharedString,
    pub shortcut: Option<&'static str>,
    pub enabled: bool,
    pub separator_before: bool,
}

/// Builds the context-menu items for `context`.
pub fn build_selection_menu_items(context: &SelectionContext) -> Vec<MenuItemSpec> {
    let has_text = !context.text.trim().is_empty();
    let has_markdown = !context.markdown.trim().is_empty();
    SelectionAction::ALL
        .into_iter()
        .map(|action| {
            let enabled = match action {
                SelectionAction::CopyMarkdown => has_markdown,
                SelectionAction::Copy
                | SelectionAction::Quote
                | SelectionAction::Ask
                | SelectionAction::Explain
                | SelectionAction::SearchProject => has_text,
            };
            MenuItemSpec {
                action,
                label: action.label().into(),
                shortcut: action.shortcut_hint(),
                enabled,
                separator_before: action.separator_before(),
            }
        })
        .collect()
}

/// Pure keyboard navigation state over [`MenuItemSpec`] items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuNavState<A = SelectionAction> {
    pub items: Vec<MenuItemSpec<A>>,
    pub active_index: Option<usize>,
}

impl<A: Copy> MenuNavState<A> {
    /// Initializes navigation on the first enabled item.
    pub fn new(items: Vec<MenuItemSpec<A>>) -> Self {
        let active_index = items.iter().position(|item| item.enabled);
        Self {
            items,
            active_index,
        }
    }

    /// Moves to the next enabled item, wrapping around.
    pub fn move_next(&mut self) -> bool {
        self.step(1)
    }

    /// Moves to the previous enabled item, wrapping around.
    pub fn move_prev(&mut self) -> bool {
        self.step(-1)
    }

    /// Jumps to the first enabled item.
    pub fn move_first(&mut self) -> bool {
        let next = self.items.iter().position(|item| item.enabled);
        self.update_active(next)
    }

    /// Jumps to the last enabled item.
    pub fn move_last(&mut self) -> bool {
        let next = self.items.iter().rposition(|item| item.enabled);
        self.update_active(next)
    }

    /// Explicitly activates `index` (e.g. on pointer hover) when enabled.
    pub fn set_active(&mut self, index: usize) -> bool {
        if self.items.get(index).is_some_and(|item| item.enabled) {
            self.update_active(Some(index))
        } else {
            false
        }
    }

    /// Returns the currently highlighted enabled action, if any.
    pub fn active_action(&self) -> Option<A> {
        let idx = self.active_index?;
        let item = self.items.get(idx)?;
        item.enabled.then_some(item.action)
    }

    fn step(&mut self, delta: isize) -> bool {
        let len = self.items.len();
        if len == 0 {
            return false;
        }
        let start = match self.active_index {
            Some(idx) => idx as isize,
            None => {
                if delta >= 0 {
                    -1
                } else {
                    len as isize
                }
            }
        };
        for offset in 1..=len {
            let candidate = (start + delta * offset as isize).rem_euclid(len as isize) as usize;
            if self.items[candidate].enabled {
                return self.update_active(Some(candidate));
            }
        }
        false
    }

    fn update_active(&mut self, next: Option<usize>) -> bool {
        if self.active_index != next {
            self.active_index = next;
            true
        } else {
            false
        }
    }
}

/// Logical key command recognized inside [`super::SelectionMenu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKeyCommand {
    MovePrev,
    MoveNext,
    MoveFirst,
    MoveLast,
    Activate,
    Close,
    Copy,
    CopyMarkdown,
    None,
}

/// Returns `true` for keyboard triggers that open a selection context menu (`Menu` key or `Shift+F10`).
pub fn is_context_menu_trigger(keystroke: &Keystroke) -> bool {
    let mods = &keystroke.modifiers;
    let key = keystroke.key.as_str();
    let plain_menu = key == "menu" && !mods.modified();
    let shift_f10 = key == "f10" && mods.shift && !mods.control && !mods.alt && !mods.platform;
    plain_menu || shift_f10
}

/// Maps a GPUI keystroke inside the context menu to a [`MenuKeyCommand`].
pub fn map_menu_key(keystroke: &Keystroke, is_mac: bool) -> MenuKeyCommand {
    let mods = &keystroke.modifiers;
    let key = keystroke.key.as_str();
    let primary_mod = if is_mac { mods.platform } else { mods.control };

    if primary_mod && !mods.alt && key == "c" {
        return if mods.shift {
            MenuKeyCommand::CopyMarkdown
        } else {
            MenuKeyCommand::Copy
        };
    }

    if mods.modified() {
        return MenuKeyCommand::None;
    }

    match key {
        "up" => MenuKeyCommand::MovePrev,
        "down" => MenuKeyCommand::MoveNext,
        "home" => MenuKeyCommand::MoveFirst,
        "end" => MenuKeyCommand::MoveLast,
        "enter" | "space" => MenuKeyCommand::Activate,
        "escape" | "tab" => MenuKeyCommand::Close,
        _ => MenuKeyCommand::None,
    }
}
