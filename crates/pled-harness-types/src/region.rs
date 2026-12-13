//! Region / geo blocks: a provider refusing a request because of where it
//! comes from, not who sends it. Shared by the provider error mapping and the
//! frontends' error text, so a block is told apart from a bad credential the
//! same way everywhere.

/// Phrases (lowercase) providers use for a geo block.
const REGION_PHRASES: &[&str] = &[
    "not available in your region",
    "not available in your country",
    "not available in your location",
    "not available in your area",
    "not available in this region",
    "not available from your",
    "not supported in your region",
    "not supported in your country",
    "not supported in your location",
    "unavailable in your region",
    "unavailable in your country",
    "unavailable for legal reasons",
    "unsupported region",
    "unsupported country",
    "region is not supported",
    "country is not supported",
    "location is not supported",
    "country, region, or territory not supported",
    "blocked in your region",
    "blocked in your country",
    "geo-block",
    "geoblock",
];

/// Whether an HTTP refusal is a geo block: HTTP 451, or a 403 (`None` = the
/// status is not known, only the text is) whose body uses region wording.
/// Other statuses with the same words are not blocks ("invalid region").
pub fn is_region_block(status: Option<u16>, text: &str) -> bool {
    match status {
        Some(451) => true,
        Some(403) | None => {
            let lower = text.to_ascii_lowercase();
            REGION_PHRASES.iter().any(|phrase| lower.contains(phrase))
        }
        Some(_) => false,
    }
}

#[cfg(test)]
#[path = "region_tests.rs"]
mod region_tests;
