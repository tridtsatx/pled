//! A question the model asks (`ask_question`) as an ACP permission prompt:
//! one option per answer, recommended first, plus a dismiss option. ACP has
//! no other client-side picker every client implements, and a question left
//! unanswered would hold the turn until the user cancels it.

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, PermissionOption, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionId as AcpSessionId, TextContent, ToolCallContent, ToolCallId, ToolCallStatus,
    ToolCallUpdate as AcpToolCallUpdate, ToolCallUpdateFields,
};
use pled_harness_types::{Question, QuestionAnswer};

#[cfg(test)]
#[path = "question_tests.rs"]
mod question_tests;

const ANSWER_OPTION_PREFIX: &str = "answer_";
const DISMISS_OPTION: &str = "dismiss";

/// The permission prompt for `question`, or `None` for a multi-select
/// question: a permission prompt picks exactly one option, and offering a
/// single pick would pass a partial answer off as the user's whole choice.
pub fn question_request_to_acp(
    session_id: &AcpSessionId,
    question: &Question,
) -> Option<RequestPermissionRequest> {
    if question.multi_select {
        return None;
    }
    let mut order: Vec<usize> = (0..question.options.len()).collect();
    // Stable: the recommended option moves to the front, the rest keep their order.
    order.sort_by_key(|index| !question.options[*index].recommended);

    let mut options: Vec<PermissionOption> = order
        .iter()
        .map(|index| {
            let option = &question.options[*index];
            let label = if option.recommended {
                format!("{} (recommended)", option.label)
            } else {
                option.label.clone()
            };
            PermissionOption::new(
                format!("{ANSWER_OPTION_PREFIX}{index}"),
                label,
                PermissionOptionKind::AllowOnce,
            )
        })
        .collect();
    options.push(PermissionOption::new(
        DISMISS_OPTION,
        "Dismiss",
        PermissionOptionKind::RejectOnce,
    ));

    let title = if question.agent.is_main() {
        question.question.clone()
    } else {
        format!("{} asks: {}", question.agent_name, question.question)
    };
    let mut fields = ToolCallUpdateFields::new()
        .title(title)
        .status(ToolCallStatus::Pending);
    let described: Vec<String> = order
        .iter()
        .map(|index| &question.options[*index])
        .filter(|option| !option.description.is_empty())
        .map(|option| format!("- {}: {}", option.label, option.description))
        .collect();
    if !described.is_empty() {
        fields = fields.content(vec![ToolCallContent::Content(Content::new(
            ContentBlock::Text(TextContent::new(described.join("\n"))),
        ))]);
    }
    let tool_call = AcpToolCallUpdate::new(ToolCallId::new(question.call_id.as_str()), fields);
    Some(RequestPermissionRequest::new(
        session_id.clone(),
        tool_call,
        options,
    ))
}

/// The answer the client's pick stands for; a dismissal, a cancelled prompt or
/// an option this question never offered answer `cancelled`.
pub fn question_answer_from_acp(
    question: &Question,
    response: &RequestPermissionResponse,
) -> QuestionAnswer {
    let RequestPermissionOutcome::Selected(SelectedPermissionOutcome { option_id, .. }) =
        &response.outcome
    else {
        return QuestionAnswer::cancelled();
    };
    option_id
        .0
        .strip_prefix(ANSWER_OPTION_PREFIX)
        .and_then(|index| index.parse::<usize>().ok())
        .filter(|index| *index < question.options.len())
        .map_or_else(QuestionAnswer::cancelled, QuestionAnswer::choice)
}
