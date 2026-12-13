use std::collections::HashSet;

use super::*;
use crate::theme::Theme;

#[test]
fn default_components_equal_the_literals_widgets_used_before_themes() {
    for theme in [Theme::dark(), Theme::light()] {
        let c = &theme.components;
        assert_eq!(c.button.radius, px(3.0));
        assert_eq!(c.button.border_width, px(1.0));
        assert_eq!((c.button.pad_x, c.button.pad_x_sm), (px(11.0), px(8.0)));
        assert_eq!((c.button.height, c.button.height_sm), (px(28.0), px(24.0)));
        assert_eq!(
            (c.button.font_size, c.button.font_size_sm),
            (px(12.5), px(12.0))
        );
        assert_eq!((c.input.radius, c.input.height), (px(2.0), px(28.0)));
        assert_eq!(c.input.bg, theme.surface_2);
        assert_eq!(
            (c.chip.height, c.chip.pad_x, c.chip.gap),
            (px(20.0), px(7.0), px(5.0))
        );
        assert_eq!((c.card.pad_x, c.card.pad_y), (px(11.0), px(7.0)));
        assert_eq!((c.popover.radius, c.popover.padding), (px(4.0), px(4.0)));
        assert_eq!(c.popover.border_color, theme.line_strong);
        assert_eq!((c.menu.height, c.menu.height_lg), (px(28.0), px(30.0)));
        assert_eq!(c.toast.width, px(340.0));
        assert_eq!(c.sidebar.height, px(30.0));
        assert_eq!((c.tab.height, c.tab.pad_x), (px(24.0), px(10.0)));
        assert_eq!(
            (c.switch.width, c.switch.height, c.switch.knob_size),
            (px(30.0), px(17.0), px(11.0))
        );
        assert_eq!(
            (c.settings_row.pad_y, c.settings_row.gap),
            (px(12.0), px(24.0))
        );
        assert_eq!(
            (c.code_block.header_height, c.code_block.row_height),
            (px(32.0), px(20.0))
        );
        assert_eq!(
            (c.diff.header_height, c.diff.row_height),
            (px(36.0), px(21.0))
        );
    }
}

#[test]
fn component_tokens_have_unique_paths_and_consistent_defaults() {
    let theme = Theme::dark();
    let mut seen = HashSet::new();
    for token in COMPONENT_TOKENS {
        assert!(seen.insert(token.path), "duplicate token {}", token.path);
        assert!(token.path.starts_with("components."), "{}", token.path);
        let default = token.default.expect("component tokens derive a default");
        assert_eq!((token.get)(&theme), default(&theme), "{}", token.path);
    }
}

#[test]
fn deriving_follows_the_base_tokens() {
    let mut theme = Theme::dark();
    theme.radii.md = px(9.0);
    theme.borders.thin = px(2.0);
    let derived = Components::derive(&theme);
    assert_eq!(derived.button.radius, px(9.0));
    assert_eq!(derived.card.border_width, px(2.0));
    assert_eq!(derived.card.radius, px(9.0));
}
