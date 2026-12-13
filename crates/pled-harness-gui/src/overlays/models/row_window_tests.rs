use pled_harness_types::ModelKind;

use super::fixtures::model;
use super::format::row_window_label;

#[test]
fn a_model_row_shows_its_window() {
    let gpt = model("devin", "gpt", "GPT", ModelKind::Chat);
    assert_eq!(row_window_label(&gpt), "200K");
}

#[test]
fn the_fusion_row_shows_no_window_even_when_the_catalog_filled_one_in() {
    let fusion = model("devin", "fusion", "Fusion", ModelKind::Chat);
    assert!(fusion.context_window.is_some());
    assert_eq!(row_window_label(&fusion), "");
}
