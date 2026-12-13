//! Language codes and negotiation: which available language serves a request.

use unic_langid::LanguageIdentifier;

/// The language every message falls back to, and the one the code is written in.
pub const FALLBACK: &str = "en";

/// The preference that means "follow the system".
pub const AUTO: &str = "auto";

/// `ru_RU.UTF-8@euro` -> `ru-RU`; `None` for anything that is not a language tag (`C`, `POSIX`).
pub fn normalize(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw.split(['.', '@']).next().unwrap_or(raw);
    // The "no language" locales parse as (nonsense) language tags.
    if raw.eq_ignore_ascii_case("C") || raw.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let tag = raw.replace('_', "-");
    tag.parse::<LanguageIdentifier>()
        .ok()
        .map(|id| id.to_string())
}

/// The languages the OS prefers, best first (Linux `LANGUAGE`/`LC_ALL`/`LC_MESSAGES`/`LANG`,
/// the macOS preferred-languages list).
pub fn system_languages() -> Vec<String> {
    sys_locale::get_locales()
        .filter_map(|l| normalize(&l))
        .collect()
}

fn primary(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

/// The available language that serves the first satisfiable request: an exact match
/// (case-insensitive), else any language with the same primary subtag (`ru` serves `ru-RU`,
/// `pt-BR` serves `pt`). [`FALLBACK`] when nothing matches.
pub fn negotiate(requested: &[String], available: &[String]) -> String {
    for want in requested {
        let Some(want) = normalize(want) else {
            continue;
        };
        if let Some(hit) = available.iter().find(|a| a.eq_ignore_ascii_case(&want)) {
            return hit.clone();
        }
        if let Some(hit) = available
            .iter()
            .find(|a| primary(a).eq_ignore_ascii_case(primary(&want)))
        {
            return hit.clone();
        }
    }
    FALLBACK.to_owned()
}

/// What a `ui.language` value asks for: the system list for [`AUTO`] (or empty), else that code.
pub fn requested(preference: &str) -> Vec<String> {
    let preference = preference.trim();
    if preference.is_empty() || preference.eq_ignore_ascii_case(AUTO) {
        system_languages()
    } else {
        vec![preference.to_owned()]
    }
}

/// The parsed id a bundle is built for; the fallback id when `code` does not parse.
pub fn langid(code: &str) -> LanguageIdentifier {
    normalize(code)
        .and_then(|c| c.parse().ok())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "locale_tests.rs"]
mod locale_tests;
