//! The global language is private to this integration test process.
use pled_harness_app::state::{ClientState, config_check_notice};
use pled_harness_config::Paths;
use pled_harness_types::{Config, TranscriptKind};

#[test]
fn config_notice_uses_the_receiving_language_and_can_be_redisplayed() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::under(root.path());
    std::fs::write(
        &paths.config_file,
        "[ui]\nauto_coppy = true\n[provider]\nmax_retries = 101\n",
    )
    .unwrap();
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    let check = pled_harness_config::check(&paths);
    pled_harness_i18n::set_language("ru");
    state.show_config_notice(check);
    let text = config_check_notice(&state.config_notice_shown).unwrap();
    assert!(text.contains("конфиг: 2 проблемы"), "{text}");
    assert!(
        text.contains("ui.auto_coppy: неизвестный ключ") && text.contains("ui.auto_copy?"),
        "{text}"
    );
    assert!(text.contains("используется 100"), "{text}");
    assert!(state.transcript.cells.iter().any(|cell| matches!(
        &cell.kind, pled_harness_app::state::transcript::CellKind::Item(TranscriptKind::Notice { text: notice, .. }) if notice == &text
    )));
    pled_harness_i18n::set_language("en");
    let text = config_check_notice(&state.config_notice_shown).unwrap();
    assert!(
        text.contains("config: 2 issues") && text.contains("did you mean ui.auto_copy?"),
        "{text}"
    );
    std::fs::write(&paths.config_file, "[bad").unwrap();
    let error = pled_harness_config::check(&paths);
    assert!(
        config_check_notice(&error)
            .unwrap()
            .contains("invalid config")
    );
    pled_harness_i18n::set_language("ru");
    assert!(
        config_check_notice(&error)
            .unwrap()
            .contains("ошибка в конфиге")
    );
}
