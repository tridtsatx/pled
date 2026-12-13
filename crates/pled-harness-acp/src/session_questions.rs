//! The model's `ask_question` over ACP: each pending question goes to the
//! client as `session/request_permission` (see `crate::question`) and the
//! pick comes back as `Request::AnswerQuestion`. The core waits on the answer,
//! so nothing here may leave a question unanswered while the turn runs: a
//! multi-select question, which a permission prompt cannot ask, is answered
//! `cancelled` at once, as `pled run` does for every question.

use pled_harness_types::QuestionAnswer;

use super::*;
use crate::question::{question_answer_from_acp, question_request_to_acp};

#[cfg(test)]
#[path = "session_questions_tests.rs"]
mod session_questions_tests;

impl SessionState {
    async fn answer_question_at_generation(
        &self,
        context: ClientEventContext,
        question: QuestionId,
        answer: QuestionAnswer,
        generation: u64,
    ) -> Result<(), AcpError> {
        let _guard = self.submission_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(AcpError::Internal("session is closed".into()));
        }
        if self.cancellation_generation() != generation {
            return Err(self.cancellation_error());
        }
        let request = Request::AnswerQuestion { question, answer };
        let request_name = request.name();
        match self.request_with_retry(context, request).await? {
            Reply::Ok => Ok(()),
            // Answered first by another client, or dropped with its turn.
            Reply::Error { message } if message == "unknown question" => Ok(()),
            Reply::Error { message } => Err(AcpError::Client(ClientError::Daemon(message))),
            other => Err(AcpError::Client(ClientError::UnexpectedReply {
                request: request_name.to_string(),
                reply: format!("{other:?}"),
            })),
        }
    }

    async fn forget_question(&self, question: &QuestionId) {
        self.handled_questions.lock().await.remove(question);
    }
}

/// Asks the client every question in `questions` it has not been asked yet and
/// sends the answers. A cancelled session or a lost client returns the error,
/// leaving the question to be asked again by the next snapshot.
pub(super) async fn handle_questions_at_generation<'a, I>(
    session: &SessionState,
    questions: I,
    acp_session_id: &AcpSessionId,
    context: ClientEventContext,
    generation: u64,
    cx: &ConnectionTo<AcpClient>,
) -> Result<(), AcpError>
where
    I: IntoIterator<Item = &'a Question> + Send,
    I::IntoIter: Send,
{
    for question in questions {
        if session.cancellation_generation() != generation {
            session.wait_for_interrupt_result(generation).await?;
            return Err(session.cancellation_error());
        }
        if !session
            .handled_questions
            .lock()
            .await
            .insert(question.id.clone())
        {
            continue;
        }
        let answer = match question_request_to_acp(acp_session_id, question) {
            None => QuestionAnswer::cancelled(),
            Some(request) => tokio::select! {
                _ = session.wait_for_cancellation(generation) => {
                    session.wait_for_interrupt_result(generation).await?;
                    session.forget_question(&question.id).await;
                    return Err(session.cancellation_error());
                }
                result = cx.send_request(request).block_task() => match result {
                    Ok(response) => question_answer_from_acp(question, &response),
                    Err(error) => {
                        session.forget_question(&question.id).await;
                        return Err(AcpError::Protocol(error));
                    }
                }
            },
        };
        if session.cancellation_generation() != generation {
            session.wait_for_interrupt_result(generation).await?;
            session.forget_question(&question.id).await;
            return Err(session.cancellation_error());
        }
        if let Err(error) = session
            .answer_question_at_generation(context.clone(), question.id.clone(), answer, generation)
            .await
        {
            if session.cancellation_generation() != generation {
                session.wait_for_interrupt_result(generation).await?;
            }
            session.forget_question(&question.id).await;
            return Err(error);
        }
    }
    Ok(())
}
