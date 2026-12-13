use super::GuiError;

#[test]
fn missing_libraries_error_names_the_cause_and_the_terminal_ui() {
    let error = GuiError::DisplayLibraries(
        "the X11 backend needs libxcb: cannot load libxcb.so.1: not found".to_string(),
    );
    let message = error.to_string();
    assert!(message.contains("libxcb.so.1"), "{message}");
    assert!(message.contains("pled tui"), "{message}");
}
