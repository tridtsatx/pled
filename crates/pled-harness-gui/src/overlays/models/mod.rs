//! Modal model picker overlay (`ModelPicker`) in two views: Simple (search and one
//! grouped list of chat models) and Advanced (scopes, fuzzy search, filter pills, sorting,
//! virtualized `uniform_list`, optional Artificial Analysis benchmarks, effort slider and
//! target role selection).

#[cfg(test)]
mod fixtures;
pub mod format;
mod kind_sections;
pub mod logic;
mod logic_sort;
pub mod picker;
mod picker_fusion;
mod picker_keys;
mod picker_layout;
mod picker_render;
mod picker_simple;
mod render_benchmarks;
mod render_chrome;
mod render_detail;
mod render_detail_stats;
mod render_row;
mod render_scopes;
mod render_sections;
mod simple_logic;
mod simple_render;
pub mod types;

#[cfg(test)]
#[path = "logic_tests.rs"]
mod logic_tests;

#[cfg(test)]
#[path = "row_window_tests.rs"]
mod row_window_tests;

#[cfg(test)]
#[path = "logic_providers_tests.rs"]
mod logic_providers_tests;

pub use format::{
    clamp_effort_for_model, context_bar_fraction, effort_description, effort_levels_for_model,
    fits_context, fuzzy_match_ranges, localized_effort_name, lookup_benchmarks, pretty_model_name,
    profile_summary, step_effort_for_model,
};
pub use logic::{
    CatalogSnapshot, FilteredModelRow, ProviderEntry, build_catalog_snapshot, resolve_selection,
    step_scope, step_selection,
};
pub use picker::{MODEL_PICKER_KEY_CONTEXT, ModelPicker};
pub use types::{
    BenchmarkRanks, ModelBenchmarks, ModelFilter, ModelPickerEvent, ModelPickerInput,
    ModelPickerView, ModelProfileSummary, ModelScope, ModelSort, ModelUseFor,
};
