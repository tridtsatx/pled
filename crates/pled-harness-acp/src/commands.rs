//! Slash commands Pled Harness advertises to an ACP client
//! (`available_commands_update`) and runs itself instead of sending them to
//! the model as prompt text.

use agent_client_protocol::v1::schema::{
    AvailableCommand, AvailableCommandsUpdate, ContentBlock, SessionUpdate,
};
use pled_harness_types::protocol::Request;

#[cfg(test)]
#[path = "commands_tests.rs"]
mod commands_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Compact,
    Clear,
}

impl Command {
    const ALL: [Self; 2] = [Self::Compact, Self::Clear];

    fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Clear => "clear",
        }
    }

    /// The TUI's `/help` texts, so both clients describe a command alike.
    fn description(self) -> &'static str {
        match self {
            Self::Compact => "compact the context now",
            Self::Clear => "forget the conversation, keep the session",
        }
    }

    pub(crate) fn request(self) -> Request {
        match self {
            Self::Compact => Request::Compact,
            Self::Clear => Request::ClearContext,
        }
    }

    /// What the client is told once the daemon has run the command.
    pub(crate) fn done_text(self) -> &'static str {
        match self {
            Self::Compact => "Context compacted.",
            Self::Clear => "Conversation cleared; the session keeps its id.",
        }
    }
}

/// The `available_commands_update` sent once a session exists.
pub(crate) fn available_commands_update() -> SessionUpdate {
    SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(
        Command::ALL
            .iter()
            .map(|command| AvailableCommand::new(command.name(), command.description()))
            .collect(),
    ))
}

/// The command `prompt` invokes: a single text block `/name`, anything after
/// the name ignored as in the TUI. A prompt with other blocks (an image, a
/// mention) is a message for the model.
pub(crate) fn parse(prompt: &[ContentBlock]) -> Option<Command> {
    let [ContentBlock::Text(text)] = prompt else {
        return None;
    };
    let name = text
        .text
        .trim()
        .strip_prefix('/')?
        .split_whitespace()
        .next()?;
    Command::ALL
        .into_iter()
        .find(|command| command.name() == name)
}
