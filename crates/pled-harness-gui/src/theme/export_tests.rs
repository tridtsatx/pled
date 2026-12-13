use gpui::px;

use super::*;
use crate::theme::val::{self, KColor, Kind, ValKind};
use crate::theme::{Components, ThemeError, ThemeSource, all_tokens, resolve};

struct One(String);

impl ThemeSource for One {
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
        Ok((id == "exported").then(|| self.0.clone()))
    }
}

fn reload(text: &str) -> Theme {
    resolve("exported", &One(text.to_owned()), &|_| true)
        .expect("exported theme loads")
        .theme
}

/// Two colors are the same theme color when every 8-bit channel agrees.
fn same_color(a: gpui::Hsla, b: gpui::Hsla) -> bool {
    val::format_color(a) == val::format_color(b)
}

#[test]
fn export_lists_every_token_with_its_description() {
    let text = export_theme(&Theme::dark());
    for token in all_tokens() {
        assert!(
            text.contains(&format!("{} = ", token.key())),
            "{} missing from the export",
            token.path
        );
        assert!(
            text.contains(token.doc),
            "{} has no doc comment",
            token.path
        );
    }
    assert!(text.contains("[meta]") && text.contains("appearance = \"dark\""));
    assert!(text.contains("[components.button]"));
}

#[test]
fn export_then_import_round_trips_the_builtins() {
    for original in [Theme::dark(), Theme::light()] {
        let text = export_theme(&original);
        let back = reload(&text);
        assert_eq!(back.mode, original.mode);
        assert_eq!(back.name, original.name);
        for token in all_tokens().filter(|t| t.kind == Kind::Color) {
            assert!(
                same_color(
                    KColor::unwrap((token.get)(&original)).expect("color"),
                    KColor::unwrap((token.get)(&back)).expect("color")
                ),
                "{} differs after a round trip",
                token.path
            );
        }
        for token in all_tokens().filter(|t| t.kind != Kind::Color) {
            assert_eq!((token.get)(&original), (token.get)(&back), "{}", token.path);
        }
        // Exporting what was imported yields the same text: the format is a fixed point.
        assert_eq!(export_theme(&back), text);
    }
}

#[test]
fn pinned_components_are_live_and_derived_ones_are_commented_out() {
    let mut theme = Theme::dark();
    theme.radii.md = px(8.0);
    theme.components = Components::derive(&theme);
    theme.components.button.height = px(40.0);

    let text = export_theme(&theme);
    assert!(
        text.contains("\nheight = 40  # Height of a regular button"),
        "{text}"
    );
    assert!(text.contains("\n# radius = 8  # Corner radius."), "{text}");

    let back = reload(&text);
    assert_eq!(back.components.button.height, px(40.0));
    assert_eq!(back.components.button.radius, px(8.0));
}

#[test]
fn tokens_set_in_the_exported_file_override_the_defaults() {
    let text = export_theme(&Theme::dark()).replace("radius_md = 3  #", "radius_md = 7  #");
    let back = reload(&text);
    assert_eq!(back.radii.md, px(7.0));
    // Components that follow the base tokens move with it.
    assert_eq!(back.components.card.radius, px(7.0));
}

#[test]
fn the_exported_file_has_no_warnings() {
    let resolved =
        resolve("exported", &One(export_theme(&Theme::light())), &|_| true).expect("loads");
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
}
