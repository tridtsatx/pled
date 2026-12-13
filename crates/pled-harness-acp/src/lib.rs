//! ACP (Agent Client Protocol) adapter for Pled Harness.
//!
//! Enables Pled Harness to act as an external ACP agent for editors such as Zed.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod commands;
pub mod config_options;
pub mod error;
pub mod mapping;
pub mod permission;
pub mod prompt;
pub mod question;
pub mod server;
pub mod session;
pub mod tool_call;
mod unified_diff;

pub use error::AcpError;
pub use permission::{permission_request_to_acp, permission_response_to_decision};
pub use prompt::{prompt_content_to_attachments, prompt_content_to_parts, prompt_content_to_text};
pub use question::{question_answer_from_acp, question_request_to_acp};
pub use server::run_server;

use pled_harness_client::ClientOptions;
use pled_harness_types::Config;

/// Runs the ACP agent server with a dedicated multi-thread tokio runtime.
pub fn run(client_opts: ClientOptions, config: Config) -> Result<(), AcpError> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(AcpError::Io)?;

    rt.block_on(server::run_server(client_opts, config))
}
