//! The two builtin themes: neutral gray dark ("graphite") and light ("pled-light").

use gpui::{BoxShadow, SharedString, point, px, rgb};

use super::{
    Borders, Components, FontFamilies, FontSizes, LayoutMetrics, Radii, Spacing, Theme, ThemeMode,
    rgba_u8,
};

impl Theme {
    /// Neutral gray dark palette (no hue in surfaces or accent).
    pub fn dark() -> Self {
        let mut theme = Self {
            id: SharedString::new_static("graphite"),
            name: SharedString::new_static("Graphite"),
            mode: ThemeMode::Dark,
            bg: rgb(0x161616).into(),
            bg_side: rgb(0x121212).into(),
            surface: rgb(0x1a1a1a).into(),
            surface_2: rgb(0x1f1f1f).into(),
            raised: rgb(0x1d1d1d).into(),
            hover: rgb(0x212121).into(),
            sel: rgb(0x292929).into(),
            line: rgb(0x262626).into(),
            line_strong: rgb(0x363636).into(),
            fg: rgb(0xd4d4d4).into(),
            fg_strong: rgb(0xf0f0f0).into(),
            fg_dim: rgb(0x8f8f8f).into(),
            fg_faint: rgb(0x7c7c7c).into(),
            accent: rgb(0xd9d9d9).into(),
            accent_text: rgb(0xe8e8e8).into(),
            on_accent: rgb(0x141414).into(),
            accent_soft: rgba_u8(255, 255, 255, 0.07),
            accent_line: rgba_u8(255, 255, 255, 0.20),
            green: rgb(0x98c379).into(),
            red: rgb(0xe46c6c).into(),
            yellow: rgb(0xf0c761).into(),
            cyan: rgb(0x6bb5d8).into(),
            violet: rgb(0xab9df2).into(),
            green_soft: rgba_u8(152, 195, 121, 0.12),
            red_soft: rgba_u8(228, 108, 108, 0.12),
            yellow_soft: rgba_u8(240, 199, 97, 0.11),
            cyan_soft: rgba_u8(107, 181, 216, 0.12),
            diff_add: rgb(0x14261a).into(),
            diff_del: rgb(0x2b1619).into(),
            diff_add_word: rgb(0x22492c).into(),
            diff_del_word: rgb(0x5a2429).into(),
            hatch: rgba_u8(228, 108, 108, 0.16),
            focus: rgb(0x8c8c8c).into(),
            scrim: rgba_u8(0, 0, 0, 0.60),
            shadow_pop: BoxShadow {
                color: rgba_u8(0, 0, 0, 0.50),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(28.0),
                spread_radius: px(0.0),
                inset: false,
            },
            shadow_modal: BoxShadow {
                color: rgba_u8(0, 0, 0, 0.60),
                offset: point(px(0.0), px(24.0)),
                blur_radius: px(64.0),
                spread_radius: px(0.0),
                inset: false,
            },
            spacing: Spacing::default(),
            radii: Radii::default(),
            borders: Borders::default(),
            fonts: FontFamilies::default(),
            font_sizes: FontSizes::default(),
            layout: LayoutMetrics::default(),
            components: Components::default(),
            #[cfg(test)]
            live: super::live::LiveToken::new(),
        };
        theme.components = Components::derive(&theme);
        theme
    }

    /// Neutral gray light palette (no hue in surfaces or accent).
    pub fn light() -> Self {
        let mut theme = Self {
            id: SharedString::new_static("pled-light"),
            name: SharedString::new_static("Pled Light"),
            mode: ThemeMode::Light,
            bg: rgb(0xfafafa).into(),
            bg_side: rgb(0xf3f3f3).into(),
            surface: rgb(0xf4f4f4).into(),
            surface_2: rgb(0xffffff).into(),
            raised: rgb(0xffffff).into(),
            hover: rgb(0xececec).into(),
            sel: rgb(0xe3e3e3).into(),
            line: rgb(0xe4e4e4).into(),
            line_strong: rgb(0xcfcfcf).into(),
            fg: rgb(0x2b2b2b).into(),
            fg_strong: rgb(0x111111).into(),
            fg_dim: rgb(0x5f5f5f).into(),
            fg_faint: rgb(0x727272).into(),
            accent: rgb(0x262626).into(),
            accent_text: rgb(0x1f1f1f).into(),
            on_accent: rgb(0xfafafa).into(),
            accent_soft: rgba_u8(0, 0, 0, 0.06),
            accent_line: rgba_u8(0, 0, 0, 0.22),
            green: rgb(0x3d7f2a).into(),
            red: rgb(0xc0392f).into(),
            yellow: rgb(0x8a6300).into(),
            cyan: rgb(0x1f6f95).into(),
            violet: rgb(0x6a52c9).into(),
            green_soft: rgba_u8(61, 127, 42, 0.10),
            red_soft: rgba_u8(192, 57, 47, 0.09),
            yellow_soft: rgba_u8(196, 150, 20, 0.13),
            cyan_soft: rgba_u8(31, 111, 149, 0.09),
            diff_add: rgb(0xe6f4e3).into(),
            diff_del: rgb(0xfbe7e6).into(),
            diff_add_word: rgb(0xc3e6bc).into(),
            diff_del_word: rgb(0xf5c4c0).into(),
            hatch: rgba_u8(192, 57, 47, 0.12),
            focus: rgb(0x707070).into(),
            scrim: rgba_u8(0, 0, 0, 0.28),
            shadow_pop: BoxShadow {
                color: rgba_u8(0, 0, 0, 0.14),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
                inset: false,
            },
            shadow_modal: BoxShadow {
                color: rgba_u8(0, 0, 0, 0.20),
                offset: point(px(0.0), px(24.0)),
                blur_radius: px(60.0),
                spread_radius: px(0.0),
                inset: false,
            },
            spacing: Spacing::default(),
            radii: Radii::default(),
            borders: Borders::default(),
            fonts: FontFamilies::default(),
            font_sizes: FontSizes::default(),
            layout: LayoutMetrics::default(),
            components: Components::default(),
            #[cfg(test)]
            live: super::live::LiveToken::new(),
        };
        theme.components = Components::derive(&theme);
        theme
    }
}
