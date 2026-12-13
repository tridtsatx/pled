use std::sync::Mutex as StdMutex;

use agent_client_protocol::v1::schema::{
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    SelectedPermissionOutcome,
};
use pled_harness_types::ids::CallId;
use pled_harness_types::{QuestionOption, QuestionOrigin};

use super::super::session_tests::{RequestLog, scripted_session_state};
use super::*;

fn question(id: &str, multi_select: bool) -> Question {
    Question::new(
        QuestionId::new(id),
        QuestionOrigin::new(AgentId::main(), "main", CallId::new("call_ask")),
        "",
        "Which one?",
        vec![
            QuestionOption::new("first", ""),
            QuestionOption::new("second", "").recommended(),
        ],
        multi_select,
        0,
    )
    .unwrap()
}

fn answers(requests: &RequestLog) -> Vec<(QuestionId, QuestionAnswer)> {
    requests
        .lock()
        .unwrap()
        .iter()
        .filter_map(|request| match request {
            Request::AnswerQuestion { question, answer } => {
                Some((question.clone(), answer.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Runs `handle_questions_at_generation` against a client that answers every
/// permission prompt with `pick`; returns the prompts the client saw.
async fn ask(
    name: &str,
    questions: Vec<Question>,
    pick: &'static str,
) -> (Vec<RequestPermissionRequest>, RequestLog) {
    let (session, server, requests) = scripted_session_state(name, |_| None).await;
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let seen_by_client = Arc::clone(&seen);
    let client = AcpClient.v1().on_receive_request(
        async move |request: RequestPermissionRequest, responder, _cx| {
            seen_by_client.lock().unwrap().push(request);
            responder.respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(pick)),
            ))
        },
        agent_client_protocol::on_receive_request!(),
    );
    let prompt_session = Arc::clone(&session);
    agent_client_protocol::Agent
        .v1()
        .connect_with(client, async move |cx| {
            handle_questions_at_generation(
                &prompt_session,
                questions.iter(),
                &AcpSessionId::new("acp_q"),
                prompt_session.client.event_context(),
                prompt_session.cancellation_generation(),
                &cx,
            )
            .await
            .unwrap();
            Ok(())
        })
        .await
        .unwrap();
    drop(session);
    server.await.unwrap();
    let seen = seen.lock().unwrap().clone();
    (seen, requests)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_reaches_the_client_and_its_pick_answers_the_model() {
    let (seen, requests) = ask("question-pick", vec![question("q_1", false)], "answer_0").await;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].tool_call.tool_call_id.0.as_ref(), "call_ask");
    assert_eq!(seen[0].options[0].option_id.0.as_ref(), "answer_1");
    assert_eq!(
        answers(&requests),
        [(QuestionId::new("q_1"), QuestionAnswer::choice(0))]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dismissed_question_answers_cancelled() {
    let (_, requests) = ask("question-dismiss", vec![question("q_1", false)], "dismiss").await;
    assert_eq!(
        answers(&requests),
        [(QuestionId::new("q_1"), QuestionAnswer::cancelled())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multi_select_question_is_answered_without_asking() {
    let (seen, requests) = ask("question-multi", vec![question("q_1", true)], "answer_0").await;
    assert!(seen.is_empty());
    assert_eq!(
        answers(&requests),
        [(QuestionId::new("q_1"), QuestionAnswer::cancelled())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_listed_again_is_asked_once() {
    let (seen, requests) = ask(
        "question-once",
        vec![question("q_1", false), question("q_1", false)],
        "answer_1",
    )
    .await;
    assert_eq!(seen.len(), 1);
    assert_eq!(answers(&requests).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_session_stops_waiting_for_the_answer() {
    let (session, server, requests) = scripted_session_state("question-cancel", |_| None).await;
    let (asked_tx, mut asked_rx) = tokio::sync::mpsc::unbounded_channel();
    let client = AcpClient.v1().on_receive_request(
        async move |request: RequestPermissionRequest, _responder, _cx| {
            asked_tx.send(request).unwrap();
            std::future::pending::<Result<(), agent_client_protocol::Error>>().await
        },
        agent_client_protocol::on_receive_request!(),
    );
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let prompt_session = Arc::clone(&session);
    let connection = tokio::spawn(async move {
        let _ = agent_client_protocol::Agent
            .v1()
            .connect_with(client, async move |cx| {
                let pending = question("q_wait", false);
                let result = handle_questions_at_generation(
                    &prompt_session,
                    std::iter::once(&pending),
                    &AcpSessionId::new("acp_q"),
                    prompt_session.client.event_context(),
                    prompt_session.cancellation_generation(),
                    &cx,
                )
                .await;
                let _ = done_tx.send(result);
                Ok(())
            })
            .await;
    });
    tokio::time::timeout(Duration::from_secs(2), asked_rx.recv())
        .await
        .unwrap()
        .unwrap();
    session.interrupt().await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), done_rx)
        .await
        .unwrap()
        .unwrap();
    assert!(result.is_err());
    assert!(answers(&requests).is_empty());
    // Forgotten, so the next snapshot listing it asks again.
    assert!(
        !session
            .handled_questions
            .lock()
            .await
            .contains(&QuestionId::new("q_wait"))
    );
    drop(session);
    server.await.unwrap();
    connection.await.unwrap();
}
