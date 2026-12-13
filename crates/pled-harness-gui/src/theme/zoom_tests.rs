use super::*;
use crate::theme::{ActiveTheme, ThemeError, ThemeSource, resolve};

struct ZoomSource<'a>(&'a str);

impl ThemeSource for ZoomSource<'_> {
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
        Ok((id == "zoom-test").then(|| self.0.to_owned()))
    }
}

fn configured_theme(text: &str) -> Theme {
    resolve("zoom-test", &ZoomSource(text), &|_| true)
        .expect("valid theme")
        .theme
}

const OVERRIDES: &str = r##"
[shape]
radius_md = 6
[spacing]
density = 1.5
[components.button]
height = 40
radius = 12
border_width = 2
font_size = 15
[components.card]
bg = "#223344"
border_color = "#556677"
"##;

#[test]
fn zoom_is_clamped_and_steps_stay_inside_the_bounds() {
    assert_eq!(clamp_zoom(0), ZOOM_MIN);
    assert_eq!(clamp_zoom(10_000), ZOOM_MAX);
    assert_eq!(step_zoom(100, 1), 110);
    assert_eq!(step_zoom(100, -1), 90);
    assert_eq!(step_zoom(ZOOM_MAX, 1), ZOOM_MAX);
    assert_eq!(step_zoom(ZOOM_MIN, -1), ZOOM_MIN);
}

#[test]
fn a_zoomed_theme_scales_text_and_layout_and_100_is_the_identity() {
    let base = Theme::dark();
    assert_eq!(base.zoomed(100), base);
    let big = base.zoomed(150);
    assert_eq!(f32::from(big.font_sizes.fs_14), 21.0);
    assert_eq!(f32::from(big.spacing.s8), 12.0);
    assert_eq!(f32::from(big.layout.row_h), 42.0);
    assert!(
        f32::from(big.components.sidebar.font_size) > f32::from(base.components.sidebar.font_size),
        "components follow the scaled tokens"
    );
    let small = base.zoomed(ZOOM_MIN);
    assert!(f32::from(small.font_sizes.fs_14) < 14.0);
}

#[test]
fn zoom_scales_baked_component_overrides_and_defaults_without_rederiving_them() {
    let base = configured_theme(OVERRIDES);
    for (percent, height, radius, border, font, padding, chip_height, diff_header) in [
        (80, 32.0, 9.5, 1.5, 12.0, 9.5, 16.0, 29.0),
        (100, 40.0, 12.0, 2.0, 15.0, 12.0, 20.0, 36.0),
        (125, 50.0, 15.0, 2.5, 19.0, 15.0, 25.0, 45.0),
    ] {
        let zoomed = base.zoomed(percent);
        assert_eq!(zoomed.components.button.height, px(height), "{percent}%");
        assert_eq!(zoomed.components.button.radius, px(radius), "{percent}%");
        assert_eq!(
            zoomed.components.button.border_width,
            px(border),
            "{percent}%"
        );
        assert_eq!(zoomed.components.button.font_size, px(font), "{percent}%");
        assert_eq!(zoomed.components.input.pad_x, px(padding), "{percent}%");
        assert_eq!(zoomed.components.chip.height, px(chip_height), "{percent}%");
        assert_eq!(
            zoomed.components.diff.header_height,
            px(diff_header),
            "{percent}%"
        );
        assert_eq!(zoomed.components.card.bg, base.components.card.bg);
        assert_eq!(
            zoomed.components.card.border_color,
            base.components.card.border_color
        );
        assert_eq!(zoomed.bg, base.bg);
        assert_eq!(zoomed.fonts, base.fonts);
    }
}

#[gpui::test]
fn zoom_changes_always_start_from_the_unscaled_configured_theme(cx: &mut gpui::TestAppContext) {
    let base = configured_theme(OVERRIDES);
    cx.update(|cx| {
        // Startup restores the saved zoom before resolving and installing the configured theme.
        Theme::set_zoom(125, cx);
        Theme::install(base.clone(), cx);
        assert_eq!(cx.theme().components.button.height, px(50.0));
        for (percent, height) in [
            (80, 32.0),
            (100, 40.0),
            (125, 50.0),
            (80, 32.0),
            (100, 40.0),
        ] {
            Theme::set_zoom(percent, cx);
            assert_eq!(Theme::zoom_percent(cx), percent);
            assert_eq!(cx.theme().components.button.height, px(height));
            assert_eq!(cx.global::<BaseTheme>().0.as_ref(), &base);
            if percent == 100 {
                assert_eq!(cx.theme(), &base);
            }
        }
    });
}

#[gpui::test]
fn reloading_a_zoomed_theme_replaces_the_unscaled_base_and_keeps_the_zoom(
    cx: &mut gpui::TestAppContext,
) {
    let base = configured_theme(OVERRIDES);
    let reloaded = configured_theme(
        r##"
[shape]
radius_md = 8
[spacing]
density = 2
[components.button]
height = 44
radius = 10
[components.card]
bg = "#abcdef"
"##,
    );
    cx.update(|cx| {
        for (percent, height, radius, padding) in [
            (80, 35.0, 8.0, 13.0),
            (100, 44.0, 10.0, 16.0),
            (125, 55.0, 12.5, 20.0),
        ] {
            Theme::install(base.clone(), cx);
            Theme::set_zoom(percent, cx);
            // File reloads, theme switches and previews all install a newly resolved base.
            Theme::install(reloaded.clone(), cx);
            assert_eq!(Theme::zoom_percent(cx), percent);
            assert_eq!(cx.theme().components.button.height, px(height));
            assert_eq!(cx.theme().components.button.radius, px(radius));
            assert_eq!(cx.theme().components.input.pad_x, px(padding));
            assert_eq!(cx.theme().components.card.bg, reloaded.components.card.bg);
            assert_eq!(cx.global::<BaseTheme>().0.as_ref(), &reloaded);

            Theme::set_zoom(100, cx);
            assert_eq!(cx.theme(), &reloaded);
        }
    });
}
