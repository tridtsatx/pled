use crate::theme::Theme;

use super::switch_colors;

#[test]
fn dark_theme_on_is_a_light_track_with_a_dark_knob() {
    let theme = Theme::dark();
    let on = switch_colors(&theme, true);
    let off = switch_colors(&theme, false);
    assert!(on.track.l > 0.7, "on track {:?}", on.track);
    assert!(on.knob.l < 0.2, "on knob {:?}", on.knob);
    assert!(off.track.l < 0.3, "off track {:?}", off.track);
    assert!(
        off.knob.l > off.track.l,
        "off knob must be lighter than its track"
    );
    assert!(
        on.track.l - off.track.l > 0.4,
        "states must read differently"
    );
}

#[test]
fn light_theme_inverts_the_states() {
    let theme = Theme::light();
    let on = switch_colors(&theme, true);
    let off = switch_colors(&theme, false);
    assert!(on.track.l < 0.3, "on track {:?}", on.track);
    assert!(on.knob.l > 0.9, "on knob {:?}", on.knob);
    assert!(off.track.l > 0.7, "off track {:?}", off.track);
    assert!(
        off.knob.l < off.track.l,
        "off knob must be darker than its track"
    );
    assert!(
        off.track.l - on.track.l > 0.4,
        "states must read differently"
    );
}

#[test]
fn switch_colors_come_from_theme_tokens() {
    for theme in [Theme::dark(), Theme::light()] {
        let on = switch_colors(&theme, true);
        assert_eq!((on.track, on.knob), (theme.accent, theme.on_accent));
        let off = switch_colors(&theme, false);
        assert_eq!((off.track, off.knob), (theme.line_strong, theme.fg_dim));
    }
}
