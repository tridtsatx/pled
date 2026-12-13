//! Per-component style tokens: the `[components.<name>]` tables of a theme file.
//!
//! Every field is concrete. [`Components::derive`] fills each one from the base tokens (radii,
//! borders, spacing, colors) when the theme does not override it, so a theme that only changes
//! `shape.radius_md` still reshapes the buttons, while `components.button.radius` pins them.
//! The defaults here equal the values the widgets hardcoded before themes existed.

use gpui::px;

use super::Theme;
use super::tokens::Token;
use super::val::{KColor, KPx, ValKind};

fn derive_with<T>(default: fn(&Theme) -> T, base: &Theme) -> T {
    default(base)
}

macro_rules! components {
    (
        $(
            $comp:ident : $ty:ident $name:literal {
                $( $field:ident : $marker:ty = $default:expr ; $doc:literal ),* $(,)?
            }
        ),* $(,)?
    ) => {
        $(
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct $ty {
                $( pub $field: <$marker as ValKind>::Ty ),*
            }
        )*

        /// Resolved style of every themable component.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Components {
            $( pub $comp: $ty ),*
        }

        impl Components {
            /// Every component field derived from the base tokens of `base`.
            pub fn derive(base: &Theme) -> Self {
                Self {
                    $( $comp: $ty { $( $field: derive_with($default, base) ),* } ),*
                }
            }
        }

        /// Component tokens in file order.
        pub static COMPONENT_TOKENS: &[Token] = &[
            $( $(
                Token {
                    path: concat!("components.", $name, ".", stringify!($field)),
                    kind: <$marker as ValKind>::KIND,
                    doc: $doc,
                    get: |t| <$marker as ValKind>::wrap(&t.components.$comp.$field),
                    set: |t, v| {
                        if let Some(value) = <$marker as ValKind>::unwrap(v) {
                            t.components.$comp.$field = value;
                        }
                    },
                    default: Some(|t| <$marker as ValKind>::wrap(&derive_with($default, t))),
                    late: false,
                    range: None,
                },
            )* )*
        ];
    };
}

components! {
    button: ButtonStyle "button" {
        radius: KPx = |t| t.radii.md; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        pad_x: KPx = |_| px(11.0); "Horizontal padding of a regular button.",
        pad_x_sm: KPx = |_| px(8.0); "Horizontal padding of a compact button.",
        height: KPx = |t| t.layout.row_h; "Height of a regular button (icon buttons are square).",
        height_sm: KPx = |_| px(24.0); "Height of a compact button.",
        font_size: KPx = |_| px(12.5); "Label size of a regular button.",
        font_size_sm: KPx = |t| t.font_sizes.fs_12; "Label size of a compact button.",
    },
    input: InputStyle "input" {
        radius: KPx = |t| t.radii.sm; "Corner radius of text fields and select boxes.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        bg: KColor = |t| t.surface_2; "Field background.",
        pad_x: KPx = |t| t.spacing.s8; "Horizontal padding.",
        height: KPx = |t| t.layout.row_h; "Height of a single-line field.",
        font_size: KPx = |t| t.font_sizes.fs_12; "Text size of select boxes.",
    },
    chip: ChipStyle "chip" {
        radius: KPx = |t| t.radii.sm; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        pad_x: KPx = |_| px(7.0); "Horizontal padding.",
        height: KPx = |_| px(20.0); "Height.",
        font_size: KPx = |t| t.font_sizes.fs_11; "Label size.",
        gap: KPx = |_| px(5.0); "Gap between the leading element and the label.",
    },
    card: CardStyle "card" {
        radius: KPx = |t| t.radii.md; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line; "Border color.",
        bg: KColor = |t| t.surface; "Background.",
        pad_x: KPx = |_| px(11.0); "Horizontal padding of the header.",
        pad_y: KPx = |_| px(7.0); "Vertical padding of the header.",
    },
    tool_card: ToolCardStyle "tool_card" {
        radius: KPx = |t| t.radii.md; "Corner radius of expanded tool output and previews.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line; "Border color.",
        bg: KColor = |t| t.surface; "Background.",
        header_height: KPx = |t| t.layout.row_h; "Height of the collapsed tool row.",
    },
    popover: PopoverStyle "popover" {
        radius: KPx = |t| t.radii.lg; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line_strong; "Border color.",
        bg: KColor = |t| t.raised; "Background.",
        padding: KPx = |t| t.spacing.s4; "Inner padding.",
    },
    menu: MenuStyle "menu" {
        radius: KPx = |t| t.radii.sm; "Corner radius of a menu row.",
        pad_x: KPx = |t| t.spacing.s8; "Horizontal padding of a menu row.",
        height: KPx = |_| px(28.0); "Height of a context-menu row.",
        height_lg: KPx = |_| px(30.0); "Minimum height of a completion-menu row.",
        font_size: KPx = |t| t.font_sizes.fs_13; "Text size of a context-menu row.",
    },
    toast: ToastStyle "toast" {
        radius: KPx = |t| t.radii.md; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        bg: KColor = |t| t.raised; "Background.",
        padding: KPx = |t| t.spacing.s8; "Inner padding.",
        width: KPx = |_| px(340.0); "Width of a toast.",
    },
    composer: ComposerStyle "composer" {
        radius: KPx = |t| t.radii.md; "Corner radius of the message box.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line; "Border color (a shell draft keeps the stronger line color).",
        bg: KColor = |t| t.surface_2; "Background.",
    },
    sidebar: SidebarStyle "sidebar" {
        radius: KPx = |t| t.radii.sm; "Corner radius of a session row.",
        border_width: KPx = |t| t.borders.thin; "Width of the border against the main pane.",
        border_color: KColor = |t| t.line; "Color of the border against the main pane.",
        bg: KColor = |t| t.bg_side; "Background.",
        pad_x: KPx = |t| t.spacing.s8; "Horizontal padding of a session row.",
        height: KPx = |_| px(30.0); "Height of a session row.",
        font_size: KPx = |t| t.font_sizes.fs_13; "Text size of a session row.",
    },
    tab: TabStyle "tab" {
        radius: KPx = |t| t.radii.sm; "Corner radius of a tab or segment.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        pad_x: KPx = |_| px(10.0); "Horizontal padding.",
        height: KPx = |_| px(24.0); "Height.",
        font_size: KPx = |t| t.font_sizes.fs_12; "Label size.",
    },
    switch: SwitchStyle "switch" {
        radius: KPx = |t| t.radii.md; "Corner radius of the track.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        width: KPx = |_| px(30.0); "Track width.",
        height: KPx = |_| px(17.0); "Track height.",
        knob_size: KPx = |_| px(11.0); "Knob edge length.",
        knob_radius: KPx = |t| t.radii.xs; "Knob corner radius.",
    },
    settings_row: SettingsRowStyle "settings_row" {
        pad_y: KPx = |t| t.spacing.s12; "Vertical padding of a setting row.",
        gap: KPx = |t| t.spacing.s24; "Gap between a row's text and its control.",
        border_width: KPx = |t| t.borders.thin; "Width of the divider under a row.",
        border_color: KColor = |t| t.line; "Color of the divider under a row.",
    },
    code_block: CodeBlockStyle "code_block" {
        radius: KPx = |t| t.radii.md; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line; "Border color.",
        bg: KColor = |t| t.bg_side; "Background.",
        header_height: KPx = |_| px(32.0); "Height of the header strip.",
        row_height: KPx = |_| px(20.0); "Height of one code line.",
        font_size: KPx = |t| t.font_sizes.code; "Code text size.",
    },
    diff: DiffStyle "diff" {
        radius: KPx = |t| t.radii.md; "Corner radius.",
        border_width: KPx = |t| t.borders.thin; "Border width.",
        border_color: KColor = |t| t.line; "Border color.",
        bg: KColor = |t| t.bg_side; "Background.",
        header_height: KPx = |_| px(36.0); "Height of the file header strip.",
        row_height: KPx = |_| px(21.0); "Height of one diff line.",
        font_size: KPx = |t| t.font_sizes.code; "Diff text size.",
    },
}

#[cfg(test)]
#[path = "components_tests.rs"]
mod components_tests;
