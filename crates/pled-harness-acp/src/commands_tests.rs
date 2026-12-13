use agent_client_protocol::v1::schema::{ImageContent, TextContent};

use super::*;

fn text(prompt: &str) -> Vec<ContentBlock> {
    vec![ContentBlock::Text(TextContent::new(prompt))]
}

#[test]
fn advertises_compact_and_clear() {
    let SessionUpdate::AvailableCommandsUpdate(update) = available_commands_update() else {
        panic!("expected an available commands update");
    };
    let names: Vec<&str> = update
        .available_commands
        .iter()
        .map(|command| command.name.as_str())
        .collect();
    assert_eq!(names, ["compact", "clear"]);
}

#[test]
fn parses_a_bare_command_and_ignores_its_arguments() {
    assert_eq!(parse(&text("/compact")), Some(Command::Compact));
    assert_eq!(parse(&text("  /clear \n")), Some(Command::Clear));
    assert_eq!(
        parse(&text("/compact keep the tests")),
        Some(Command::Compact)
    );
}

#[test]
fn other_prompts_go_to_the_model() {
    assert_eq!(parse(&text("compact")), None);
    assert_eq!(parse(&text("/compactify")), None);
    assert_eq!(parse(&text("/unknown")), None);
    assert_eq!(parse(&text("please /clear it")), None);
    assert_eq!(parse(&text("/")), None);
    let mut with_image = text("/clear");
    with_image.push(ContentBlock::Image(ImageContent::new("aGk=", "image/png")));
    assert_eq!(parse(&with_image), None);
}
