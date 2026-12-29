use pled_harness_config::Paths;
use pled_harness_types::SessionId;
use serde_json::Value;
use tempfile::tempdir;

use std::path::{Path, PathBuf};

use super::{
    MAX_PINNED_PROJECTS, MAX_SPOILER_IDS, SessionSpoilers, load_cli_offered, load_gui_pref,
    load_ladybug_shown, load_model_picker_view, load_onboarding_skipped, load_pinned_projects,
    load_rail_detail_width, load_rail_width, load_session_spoilers, load_ui_zoom, save_cli_offered,
    save_gui_pref, save_ladybug_shown, save_model_picker_view, save_onboarding_skipped,
    save_pinned_projects, save_rail_detail_width, save_rail_width, save_session_spoilers,
    save_ui_zoom, with_project_pin,
};

#[test]
fn rail_width_round_trips_and_keeps_other_keys() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_rail_width(&paths), None);

    save_gui_pref(&paths, "other", Some(Value::Bool(true))).expect("save other");
    save_rail_width(&paths, Some(412.6)).expect("save width");
    assert_eq!(load_rail_width(&paths), Some(413.0));
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));

    save_rail_width(&paths, None).expect("reset width");
    assert_eq!(load_rail_width(&paths), None);
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));
}

#[test]
fn rail_detail_width_is_its_own_key() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_rail_detail_width(&paths), None);

    save_rail_width(&paths, Some(400.0)).expect("save rail");
    save_rail_detail_width(&paths, Some(512.4)).expect("save detail");
    assert_eq!(load_rail_detail_width(&paths), Some(512.0));
    assert_eq!(load_rail_width(&paths), Some(400.0));

    save_rail_detail_width(&paths, None).expect("reset detail");
    assert_eq!(load_rail_detail_width(&paths), None);
    assert_eq!(load_rail_width(&paths), Some(400.0));
}

#[test]
fn invalid_rail_width_is_ignored() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    save_gui_pref(&paths, "rail_width_px", Some(Value::String("wide".into()))).expect("save");
    assert_eq!(load_rail_width(&paths), None);
    save_gui_pref(&paths, "rail_width_px", Some(Value::from(-5))).expect("save");
    assert_eq!(load_rail_width(&paths), None);
}

#[test]
fn ui_zoom_round_trips_clamped_and_100_clears_the_key() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_ui_zoom(&paths), None);
    save_ui_zoom(&paths, 130).expect("save");
    assert_eq!(load_ui_zoom(&paths), Some(130));
    save_gui_pref(&paths, "ui_zoom_percent", Some(Value::from(9_999))).expect("save");
    assert_eq!(load_ui_zoom(&paths), Some(crate::theme::ZOOM_MAX));
    save_ui_zoom(&paths, 100).expect("save");
    assert_eq!(load_ui_zoom(&paths), None);
}

#[test]
fn pinned_projects_round_trip_in_order_and_empty_clears_the_key() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert!(load_pinned_projects(&paths).is_empty());

    let projects = vec![PathBuf::from("/b"), PathBuf::from("/a")];
    save_pinned_projects(&paths, &projects).expect("save");
    assert_eq!(load_pinned_projects(&paths), projects);

    save_pinned_projects(&paths, &[]).expect("clear");
    assert_eq!(load_gui_pref(&paths, "pinned_projects"), None);
}

#[test]
fn a_damaged_pinned_projects_value_reads_as_what_is_usable() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    save_gui_pref(&paths, "pinned_projects", Some(Value::from("not a list"))).expect("save");
    assert!(load_pinned_projects(&paths).is_empty());

    let mixed = serde_json::json!(["/a", 5, "", "/a", "/b"]);
    save_gui_pref(&paths, "pinned_projects", Some(mixed)).expect("save");
    assert_eq!(
        load_pinned_projects(&paths),
        [PathBuf::from("/a"), PathBuf::from("/b")]
    );
}

#[test]
fn pinning_a_project_appends_unpinning_removes_and_the_list_is_capped() {
    let a = PathBuf::from("/a");
    let one = with_project_pin(&[], &a, true).expect("pinned");
    assert_eq!(one, std::slice::from_ref(&a));
    assert_eq!(with_project_pin(&one, &a, true), None, "already pinned");
    assert_eq!(with_project_pin(&one, &a, false), Some(Vec::new()));
    assert_eq!(with_project_pin(&[], &a, false), None, "was not pinned");

    let full: Vec<PathBuf> = (0..MAX_PINNED_PROJECTS)
        .map(|n| PathBuf::from(format!("/p{n}")))
        .collect();
    assert_eq!(with_project_pin(&full, Path::new("/extra"), true), None);
    assert!(with_project_pin(&full, Path::new("/p3"), false).is_some());
}

#[test]
fn model_picker_view_defaults_to_simple_and_round_trips() {
    use crate::overlays::models::ModelPickerView;
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_model_picker_view(&paths), ModelPickerView::Simple);

    save_gui_pref(&paths, "other", Some(Value::Bool(true))).expect("save other");
    save_model_picker_view(&paths, ModelPickerView::Advanced).expect("save view");
    assert_eq!(load_model_picker_view(&paths), ModelPickerView::Advanced);
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));

    save_model_picker_view(&paths, ModelPickerView::Simple).expect("save view");
    assert_eq!(load_model_picker_view(&paths), ModelPickerView::Simple);
}

#[test]
fn unknown_model_picker_view_reads_as_the_default() {
    use crate::overlays::models::ModelPickerView;
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    save_gui_pref(
        &paths,
        "model_picker_view",
        Some(Value::String("dense".into())),
    )
    .expect("save");
    assert_eq!(load_model_picker_view(&paths), ModelPickerView::Simple);
    save_gui_pref(&paths, "model_picker_view", Some(Value::from(3))).expect("save");
    assert_eq!(load_model_picker_view(&paths), ModelPickerView::Simple);
}

#[test]
fn ladybug_last_walk_round_trips_and_keeps_other_keys() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_ladybug_shown(&paths), None);
    save_rail_width(&paths, Some(300.0)).expect("save width");
    save_ladybug_shown(&paths, 1_800_000_000_000).expect("save");
    assert_eq!(load_ladybug_shown(&paths), Some(1_800_000_000_000));
    assert_eq!(load_rail_width(&paths), Some(300.0));
    save_gui_pref(&paths, "ladybug_shown_ms", Some(Value::String("x".into()))).expect("save");
    assert_eq!(load_ladybug_shown(&paths), None);
}

#[test]
fn onboarding_skip_round_trips_and_keeps_other_keys() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert!(!load_onboarding_skipped(&paths));

    save_gui_pref(&paths, "other", Some(Value::Bool(true))).expect("save other");
    save_onboarding_skipped(&paths, true).expect("save skip");
    assert!(load_onboarding_skipped(&paths));
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));

    save_onboarding_skipped(&paths, false).expect("clear skip");
    assert!(!load_onboarding_skipped(&paths));
}

#[test]
fn cli_offer_is_remembered_and_keeps_other_keys() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    save_rail_width(&paths, Some(300.0)).expect("save width");
    assert!(!load_cli_offered(&paths));

    save_cli_offered(&paths).expect("save offer");
    assert!(load_cli_offered(&paths));
    assert_eq!(load_rail_width(&paths), Some(300.0));
}

#[test]
fn session_spoilers_round_trip_and_default_clears_key() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert_eq!(load_session_spoilers(&paths), SessionSpoilers::default());

    save_gui_pref(&paths, "other", Some(Value::Bool(true))).expect("save other");
    let mut spoilers = SessionSpoilers::default();
    assert!(spoilers.set_many(&[SessionId::new("ses_b"), SessionId::new("ses_a")], true));
    assert!(!spoilers.set_many(&[SessionId::new("ses_a")], true));
    save_session_spoilers(&paths, &spoilers).expect("save spoilers");
    let loaded = load_session_spoilers(&paths);
    assert_eq!(loaded, spoilers);
    assert!(loaded.is_spoilered(&SessionId::new("ses_a")));
    assert!(!loaded.is_spoilered(&SessionId::new("ses_c")));
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));

    assert!(spoilers.set_all(true));
    assert!(!spoilers.set_all(true));
    assert!(spoilers.set_many(&[SessionId::new("ses_keep")], false));
    save_session_spoilers(&paths, &spoilers).expect("save all mode");
    let loaded = load_session_spoilers(&paths);
    assert!(loaded.all);
    assert!(loaded.is_spoilered(&SessionId::new("ses_new")));
    assert!(!loaded.is_spoilered(&SessionId::new("ses_keep")));

    assert!(spoilers.set_all(false));
    assert!(spoilers.is_empty());
    save_session_spoilers(&paths, &spoilers).expect("clear spoilers");
    assert_eq!(load_gui_pref(&paths, "session_spoilers"), None);
    assert_eq!(load_gui_pref(&paths, "other"), Some(Value::Bool(true)));
}

#[test]
fn session_spoilers_recover_from_damaged_json_and_respect_cap() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    save_gui_pref(&paths, "session_spoilers", Some(Value::from("bad"))).expect("save");
    assert_eq!(load_session_spoilers(&paths), SessionSpoilers::default());

    let mut too_many: Vec<Value> = (0..(MAX_SPOILER_IDS + 20))
        .map(|i| Value::String(format!("s{i:04}")))
        .collect();
    too_many.insert(0, Value::from(42));
    too_many.insert(1, Value::String(String::new()));
    too_many.push(Value::String("s0001".to_owned()));
    save_gui_pref(
        &paths,
        "session_spoilers",
        Some(serde_json::json!({ "all": true, "ids": too_many })),
    )
    .expect("save");
    let loaded = load_session_spoilers(&paths);
    assert!(loaded.all);
    assert_eq!(loaded.ids.len(), MAX_SPOILER_IDS);

    let mut capped = SessionSpoilers::default();
    let batch: Vec<SessionId> = (0..(MAX_SPOILER_IDS + 10))
        .map(|i| SessionId::new(format!("id_{i:04}")))
        .collect();
    assert!(capped.set_many(&batch, true));
    assert_eq!(capped.ids.len(), MAX_SPOILER_IDS);
    assert!(!capped.set_many(&[SessionId::new("extra")], true));
    assert!(capped.prune(&[SessionId::new("id_0000")]));
    assert!(!capped.prune(&[SessionId::new("id_0000")]));
    assert_eq!(capped.ids.len(), MAX_SPOILER_IDS - 1);
}
