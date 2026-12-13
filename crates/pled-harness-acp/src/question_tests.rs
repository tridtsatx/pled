use agent_client_protocol::v1::schema::PermissionOptionId;
use pled_harness_types::ids::{AgentId, CallId, QuestionId};
use pled_harness_types::{QuestionOption, QuestionOrigin};

use super::*;

fn question(multi_select: bool) -> Question {
    Question::new(
        QuestionId::new("q_1"),
        QuestionOrigin::new(AgentId::main(), "main", CallId::new("call_ask")),
        "Storage",
        "Where should sessions live?",
        vec![
            QuestionOption::new("SQLite", "one file, transactional"),
            QuestionOption::new("JSON files", "").recommended(),
            QuestionOption::new("Memory", "lost on restart"),
        ],
        multi_select,
        0,
    )
    .unwrap()
}

fn pick(option: &str) -> RequestPermissionResponse {
    RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
        SelectedPermissionOutcome::new(PermissionOptionId::new(option)),
    ))
}

#[test]
fn options_put_the_recommended_answer_first_and_end_with_dismiss() {
    let request = question_request_to_acp(&AcpSessionId::new("s"), &question(false)).unwrap();
    let options: Vec<(&str, &str)> = request
        .options
        .iter()
        .map(|option| (option.option_id.0.as_ref(), option.name.as_str()))
        .collect();
    assert_eq!(
        options,
        [
            ("answer_1", "JSON files (recommended)"),
            ("answer_0", "SQLite"),
            ("answer_2", "Memory"),
            ("dismiss", "Dismiss"),
        ]
    );
    assert_eq!(request.tool_call.tool_call_id.0.as_ref(), "call_ask");
    assert_eq!(
        request.tool_call.fields.title.as_deref(),
        Some("Where should sessions live?")
    );
    let Some(content) = &request.tool_call.fields.content else {
        panic!("descriptions should be shown");
    };
    let ToolCallContent::Content(Content {
        content: ContentBlock::Text(text),
        ..
    }) = &content[0]
    else {
        panic!("descriptions should be text");
    };
    assert_eq!(
        text.text,
        "- SQLite: one file, transactional\n- Memory: lost on restart"
    );
}

#[test]
fn a_subagent_question_names_the_asking_agent() {
    let mut question = question(false);
    question.agent = AgentId::new("agt_1");
    question.agent_name = "explorer".into();
    let request = question_request_to_acp(&AcpSessionId::new("s"), &question).unwrap();
    assert_eq!(
        request.tool_call.fields.title.as_deref(),
        Some("explorer asks: Where should sessions live?")
    );
}

#[test]
fn multi_select_is_not_offered_as_a_single_pick() {
    assert!(question_request_to_acp(&AcpSessionId::new("s"), &question(true)).is_none());
}

#[test]
fn the_pick_maps_back_to_the_original_option_index() {
    let question = question(false);
    assert_eq!(
        question_answer_from_acp(&question, &pick("answer_2")),
        QuestionAnswer::choice(2)
    );
    assert_eq!(
        question_answer_from_acp(&question, &pick("dismiss")),
        QuestionAnswer::cancelled()
    );
    assert_eq!(
        question_answer_from_acp(&question, &pick("answer_9")),
        QuestionAnswer::cancelled()
    );
    assert_eq!(
        question_answer_from_acp(
            &question,
            &RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled)
        ),
        QuestionAnswer::cancelled()
    );
}
