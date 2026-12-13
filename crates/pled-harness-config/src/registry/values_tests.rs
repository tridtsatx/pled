//! Effective setting values with and without environment overrides.

use super::*;
use crate::registry::find_entry;

#[test]
fn value_origin_covers_default_global_and_env() {
    let cfg = Config::default();

    // Nothing overrides `ui.auto_copy` — the registry default is in effect.
    let auto_copy = find_entry("ui.auto_copy").unwrap();
    assert_eq!(value_origin(&cfg, auto_copy), Origin::Default);
    assert_eq!(value_origin(&cfg, auto_copy).as_str(), "default");

    // A value differing from the default came from the user config — the only
    // settings file Pled Harness has.
    let mut overridden = cfg.clone();
    overridden.ui.auto_copy = false;
    assert_eq!(value_origin(&overridden, auto_copy), Origin::Global);

    // An env-overridable key reports Env the moment its var is set — even
    // when the file or the in-memory value agrees with the default.
    let effort = find_entry("provider.effort").unwrap();
    assert_eq!(
        value_origin_with(&cfg, effort, |var| var == "PLED_EFFORT"),
        Origin::Env
    );
    // A var mapped to another key does not leak onto this one.
    assert_eq!(
        value_origin_with(&cfg, effort, |var| var == "PLED_MODEL"),
        Origin::Default
    );
    // Env wins over a file-set value.
    let mut file_set = cfg.clone();
    file_set.provider.effort = Some(Effort::Max);
    assert_eq!(
        value_origin_with(&file_set, effort, |var| var == "PLED_EFFORT"),
        Origin::Env
    );

    // `Project` is reserved for a layer that does not exist yet — the variant
    // is part of the contract even though nothing returns it.
    assert_eq!(Origin::Project.as_str(), "project");
}
