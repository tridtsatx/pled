//! The interface language as a client setting: applying `ui.language` and listing the
//! languages a picker offers. The messages live in `pled-harness-i18n`.

use pled_harness_config::Paths;

#[cfg(test)]
#[path = "language_tests.rs"]
mod language_tests;

/// One entry of the language picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What `ui.language` is set to.
    pub value: String,
    /// What the picker shows.
    pub label: String,
}

/// Makes `language` (a `ui.language` value) the language of this process, reading the user's
/// files from `paths`. Returns whether anything changed, which is when the screen must
/// redraw; asking for the language already in use costs nothing.
pub fn apply(paths: &Paths, language: &str) -> bool {
    pled_harness_i18n::init(&paths.locales_dir());
    pled_harness_i18n::set_language(language)
}

/// `auto`, then every language the process can speak, each under its own name. Reads the
/// user's locale directory: call it when a picker opens, not per frame.
pub fn choices() -> Vec<Choice> {
    let mut out = vec![Choice {
        value: pled_harness_i18n::AUTO.to_owned(),
        label: pled_harness_i18n::t!("settings-language-auto"),
    }];
    out.extend(
        pled_harness_i18n::available_languages()
            .into_iter()
            .map(|language| Choice {
                label: language.name,
                value: language.code,
            }),
    );
    out
}
