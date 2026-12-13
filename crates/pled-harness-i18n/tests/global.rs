//! The process-wide language. One test binary, one process: the tests share the global, so
//! they take a lock and each starts from a language of its own choosing.

use std::sync::Mutex;

use pled_harness_i18n::{
    available_languages, current_language, generation, init, set_language, t, tr,
};

static LOCK: Mutex<()> = Mutex::new(());

fn locked() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn user_dir(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).expect("write");
    }
    dir
}

#[test]
fn switching_language_changes_the_text_and_the_generation() {
    let _guard = locked();
    let dir = user_dir(&[]);
    init(dir.path());
    set_language("en");
    let before = generation();
    assert_eq!(t!("common-reset"), "Reset");
    assert!(set_language("ru"));
    assert_eq!(current_language(), "ru");
    assert_eq!(t!("common-reset"), "Сбросить");
    assert!(generation() > before);
    // Asking for what is already in use costs nothing and moves nothing.
    let now = generation();
    assert!(!set_language("ru"));
    assert_eq!(generation(), now);
    set_language("en");
}

#[test]
fn a_user_file_adds_a_language_and_the_rest_falls_back_to_english() {
    let _guard = locked();
    let dir = user_dir(&[(
        "fr.ftl",
        "lang-name = Français\ncommon-reset = Réinitialiser\n",
    )]);
    init(dir.path());
    assert!(set_language("fr"));
    assert_eq!(current_language(), "fr");
    assert_eq!(t!("common-reset"), "Réinitialiser");
    assert_eq!(
        t!("common-apply"),
        "Apply",
        "a message the file lacks is English"
    );
    let fr = available_languages()
        .into_iter()
        .find(|l| l.code == "fr")
        .expect("fr listed");
    assert_eq!(
        (fr.name.as_str(), fr.embedded, fr.user_file),
        ("Français", false, true)
    );
    set_language("en");
}

#[test]
fn a_user_file_overrides_single_messages_of_a_built_in_language() {
    let _guard = locked();
    let dir = user_dir(&[("ru.ftl", "common-reset = Обнулить\n")]);
    init(dir.path());
    set_language("ru");
    assert_eq!(t!("common-reset"), "Обнулить");
    assert_eq!(t!("common-apply"), "Применить");
    let ru = available_languages()
        .into_iter()
        .find(|l| l.code == "ru")
        .expect("ru listed");
    assert!(ru.embedded && ru.user_file);
    set_language("en");
}

#[test]
fn an_unknown_language_and_a_missing_key_never_break_the_ui() {
    let _guard = locked();
    let dir = user_dir(&[(
        "broken.ftl",
        "this is ( not fluent\ncommon-reset = Still works\n",
    )]);
    init(dir.path());
    set_language("klingon");
    assert_eq!(current_language(), "en");
    assert_eq!(tr("no-such-message"), "no-such-message");
    // A file with a bad line keeps what parsed.
    set_language("broken");
    assert_eq!(t!("common-reset"), "Still works");
    set_language("en");
}

#[test]
fn reload_picks_up_an_edited_user_file() {
    let _guard = locked();
    let dir = user_dir(&[("fr.ftl", "common-reset = Un\n")]);
    init(dir.path());
    set_language("fr");
    assert_eq!(t!("common-reset"), "Un");
    std::fs::write(dir.path().join("fr.ftl"), "common-reset = Deux\n").expect("write");
    pled_harness_i18n::reload();
    assert_eq!(t!("common-reset"), "Deux");
    set_language("en");
}
