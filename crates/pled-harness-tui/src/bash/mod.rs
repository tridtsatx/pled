//! Client-side bash mode (`!` prompt prefix): re-exports the UI-agnostic
//! execution and completion logic from `pled_harness_app::bash` and the shared
//! tokenizer / command splitter from `pled_harness_render::bash` (the GUI colours
//! the same spans from its own theme).

pub use pled_harness_app::bash::{
    BASH_HISTORY_CAP, BASH_OUTPUT_CAP_BYTES, BashOutput, Candidate, INTERACTIVE_PROGRAMS,
    command_text, complete, interactive_command, is_bash_mode, is_interactive, record_history,
    run_captured, truncate_output,
};
pub use pled_harness_render::bash::{
    BashSpan, CommandParts, EnvAssignment, span_start, split_command, tokenize,
};
