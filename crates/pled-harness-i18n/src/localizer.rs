//! One language's messages plus the English fallback, ready to answer lookups.

use fluent_bundle::FluentArgs;
use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;

use crate::arg::Arg;
use crate::catalog;
use crate::locale::{self, FALLBACK};

type Bundle = FluentBundle<FluentResource>;

/// A language ready to translate: its own bundle and English behind it. Lookups take `&self`
/// and the type is `Send + Sync`, so the global holds it in an `Arc` and every thread reads it.
pub struct Localizer {
    code: String,
    primary: Option<Bundle>,
    fallback: Bundle,
}

/// What loading a language found wrong; never fatal, a bad line costs only its message.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LoadReport {
    /// Syntax errors in the files, by source name.
    pub syntax_errors: Vec<(String, usize)>,
    /// Message ids two files of one language both define (the first one wins).
    pub duplicates: Vec<String>,
}

impl Localizer {
    /// The embedded `code` (and English behind it), with `user` text layered over each: the
    /// user file for `code` overrides it, the user file for English overrides the fallback.
    pub fn load(code: &str, user: &UserFiles) -> (Self, LoadReport) {
        let mut report = LoadReport::default();
        let fallback = build(FALLBACK, user.get(FALLBACK), &mut report);
        let primary = (!code.eq_ignore_ascii_case(FALLBACK))
            .then(|| build(code, user.get(code), &mut report));
        (
            Self {
                code: code.to_owned(),
                primary,
                fallback,
            },
            report,
        )
    }

    /// English only, no user files: what the process speaks before `init`.
    pub fn builtin() -> Self {
        Self::load(FALLBACK, &UserFiles::default()).0
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// The message `key`, `None` when neither the language nor English has it.
    pub fn get(&self, key: &str, args: &[(&str, Arg)]) -> Option<String> {
        let mut fluent_args = FluentArgs::new();
        for (name, value) in args {
            fluent_args.set(*name, value.to_fluent());
        }
        let args = (!args.is_empty()).then_some(&fluent_args);
        [self.primary.as_ref(), Some(&self.fallback)]
            .into_iter()
            .flatten()
            .find_map(|bundle| format(bundle, key, args))
    }
}

fn format(bundle: &Bundle, key: &str, args: Option<&FluentArgs>) -> Option<String> {
    let pattern = bundle.get_message(key)?.value()?;
    let mut errors = Vec::new();
    Some(
        bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned(),
    )
}

fn build(code: &str, user: Option<&str>, report: &mut LoadReport) -> Bundle {
    let mut bundle = Bundle::new_concurrent(vec![locale::langid(code)]);
    // The isolation marks Fluent puts around placeables would show in a terminal.
    bundle.set_use_isolating(false);
    for (area, source) in catalog::embedded_sources(code) {
        let (resource, errors) = catalog::parse(source);
        if errors > 0 {
            report
                .syntax_errors
                .push((format!("{code}/{area}.ftl"), errors));
        }
        if let Err(conflicts) = bundle.add_resource(resource) {
            report
                .duplicates
                .extend(conflicts.iter().map(ToString::to_string));
        }
    }
    if let Some(source) = user {
        let (resource, errors) = catalog::parse(source);
        if errors > 0 {
            report
                .syntax_errors
                .push((format!("{code} (user file)"), errors));
        }
        bundle.add_resource_overriding(resource);
    }
    bundle
}

/// The user `.ftl` files read from the locale directory, by language code.
#[derive(Debug, Default, Clone)]
pub struct UserFiles(pub std::collections::BTreeMap<String, String>);

impl UserFiles {
    pub fn get(&self, code: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(code))
            .map(|(_, v)| v.as_str())
    }
}
