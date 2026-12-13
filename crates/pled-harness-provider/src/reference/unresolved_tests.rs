//! Dev-only measurement: which model ids a reference catalog does not know.
//!
//! ```text
//! PLED_REFERENCE_BLOB=/path/models.json.zstd \
//! PLED_CATALOG_JSON=/path/catalog.json \   # optional: a copy of the on-disk model catalog
//!   cargo test -p pled-harness-provider unresolved -- --ignored --nocapture
//! ```

use super::index::ReferenceIndex;

fn blob() -> Option<ReferenceIndex> {
    let path = std::env::var_os("PLED_REFERENCE_BLOB")?;
    let bytes = std::fs::read(path).expect("read the reference blob");
    Some(crate::reference::parse_blob(&bytes).expect("parse the reference blob"))
}

/// Ids shaped like what a Devin catalog lists (the live one needs a login).
const DEVIN_SHAPED: &[&str] = &[
    "claude-4-sonnet",
    "claude-4-opus",
    "claude-4-5-sonnet",
    "claude-3-7-sonnet",
    "claude-sonnet-4-5",
    "gpt-5",
    "gpt-5-codex",
    "gemini-2-5-pro",
    "o3",
    "grok-4",
    "kimi-k2",
    "glm-4-6",
    "swe-1-5",
    "swe-1-6-fast",
    "swe-2-1",
];

#[test]
#[ignore = "needs PLED_REFERENCE_BLOB; prints the ids the catalog does not resolve"]
fn unresolved_models() {
    let Some(index) = blob() else {
        eprintln!("PLED_REFERENCE_BLOB is not set");
        return;
    };
    let mut missing: Vec<(String, String)> = Vec::new();
    let mut total = 0usize;
    for provider in crate::builtin::builtin_providers() {
        for model in provider.models {
            total += 1;
            if index.resolve(model.id).is_none() {
                missing.push((provider.id.to_string(), model.id.to_string()));
            }
        }
    }
    for id in DEVIN_SHAPED {
        total += 1;
        if index.resolve(id).is_none() {
            missing.push(("devin-shaped".to_string(), (*id).to_string()));
        }
    }
    if let Some(path) = std::env::var_os("PLED_CATALOG_JSON") {
        let text = std::fs::read_to_string(path).expect("read the catalog copy");
        let cache: crate::catalog_cache::CatalogDiskCache =
            serde_json::from_str(&text).expect("parse the catalog copy");
        for (provider, record) in cache.providers {
            for model in record.models {
                total += 1;
                if index.resolve(&model.route.model).is_none() {
                    missing.push((format!("cache:{provider}"), model.route.model));
                }
            }
        }
    }
    eprintln!("{} of {total} do not resolve:", missing.len());
    for (provider, id) in &missing {
        eprintln!("  {provider}\t{id}");
    }
}
