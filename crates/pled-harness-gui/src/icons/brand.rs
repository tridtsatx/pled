//! Provider brand icons: the monochrome lobe-icons set (MIT, lobehub/lobe-icons;
//! licence beside the files in `assets/icons/brand`), embedded in the binary and
//! tinted with the caller's colour like every other icon. Which key a provider
//! gets is decided in one place, `pled_harness_types::brand::icon_key`.

use gpui::{AnyElement, Hsla, IntoElement, Pixels, Styled, div, svg};

use super::cloud_icon;

macro_rules! brand_icons {
    ($($key:literal),* $(,)?) => {
        /// `(key, svg bytes)`.
        const BRAND: &[(&str, &[u8])] = &[
            $(($key, include_bytes!(concat!("../../assets/icons/brand/", $key, ".svg")))),*
        ];
    };
}

brand_icons!(
    "anthropic",
    "antigravity",
    "cerebras",
    "chutes",
    "claude",
    "deepinfra",
    "deepseek",
    "devin",
    "fireworks",
    "gemini",
    "groq",
    "huggingface",
    "kimi",
    "lmstudio",
    "minimax",
    "mistral",
    "moonshot",
    "nebius",
    "nvidia",
    "ollama",
    "openai",
    "opencode",
    "openrouter",
    "qwen",
    "siliconcloud",
    "stepfun",
    "tencent",
    "together",
    "volcengine",
    "xai",
    "zai",
    "zhipu",
);

/// The embedded SVG of brand icon `key`, if there is one.
pub(crate) fn brand_svg(key: &str) -> Option<&'static [u8]> {
    BRAND
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, bytes)| *bytes)
}

/// The brand icon `key` (a `pled_harness_types::brand::icon_key` result) as a
/// square of `size`, filled with `color`. The SVG travels with the element, not through the
/// app's asset source: an embedding host serves none of Pled Harness's paths.
pub fn brand_icon(key: &str, color: Hsla, size: Pixels) -> AnyElement {
    let Some(bytes) = brand_svg(key) else {
        return div().size(size).flex_shrink_0().into_any_element();
    };
    svg()
        .data(bytes)
        .size(size)
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

/// The icon of a provider whose `pled_harness_types::brand::icon_key` is `key`: its brand icon,
/// else a neutral cloud. Every provider row (API, external CLI, first run) draws through it.
pub fn provider_icon(key: Option<&str>, color: Hsla, size: Pixels) -> AnyElement {
    match key {
        Some(key) => brand_icon(key, color, size),
        None => cloud_icon(color, size).into_any_element(),
    }
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod brand_tests;
