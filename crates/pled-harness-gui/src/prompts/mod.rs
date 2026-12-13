//! Interactive prompt cards for tool permission requests and model questions.

pub mod inline_input;
pub mod logic;
pub mod permission;
mod permission_render;
pub mod question;
mod question_render;

pub use inline_input::{INLINE_INPUT_KEY_CONTEXT, InlineInput};
pub use logic::{
    ExplainState, PermissionBody, PermissionKeyAction, PermissionOptionSpec, QuestionDraft,
    QuestionKeyAction, RiskTone, apply_option_pick, assemble_question_answer,
    can_submit_question_step, cap_deny_reason, cap_free_text, default_permission_decision,
    extract_edit_path, is_edit_tool, map_permission_key, map_question_key, parse_permission_body,
    permission_options, risk_chip_label, risk_tone_for_request,
};
pub use permission::{
    PERMISSION_KEY_CONTEXT, PermissionCard, PermissionDecisionCallback, PermissionExplainCallback,
};
pub use question::{QUESTION_KEY_CONTEXT, QuestionAnswerCallback, QuestionCard};
