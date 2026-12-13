//! User-question registration, transcript publication, and answer delivery.

use pled_harness_tools::ToolError;

use super::SessionHost;

impl SessionHost {
    pub(super) async fn ask_question_inner(
        &self,
        call_id: &pled_harness_types::CallId,
        header: String,
        question: String,
        options: Vec<pled_harness_types::QuestionOption>,
        multi_select: bool,
    ) -> Result<pled_harness_types::QuestionAnswer, ToolError> {
        let owner = self.owner_agent();
        let agent_id = owner
            .as_ref()
            .map(|agent| agent.id())
            .unwrap_or_else(|| self.agent.clone());
        let agent_name = owner
            .as_ref()
            .map(|agent| {
                agent
                    .info
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .name
                    .clone()
            })
            .unwrap_or_else(|| "main".to_string());

        let question = pled_harness_types::Question::new(
            pled_harness_types::QuestionId::generate(),
            pled_harness_types::QuestionOrigin::new(agent_id.clone(), agent_name, call_id.clone()),
            header,
            question,
            options,
            multi_select,
            pled_harness_types::now_ms(),
        )
        .map_err(|e| ToolError::invalid(e.to_string()))?;

        let Some(rx) = self.session.questions.register(question.clone()) else {
            return Err(ToolError::Failed(
                "too many questions are already waiting for an answer".to_string(),
            ));
        };
        let cancelled_before_publish = owner
            .as_ref()
            .and_then(|agent| agent.cancel.lock().ok().and_then(|token| token.clone()))
            .is_some_and(|token| token.is_cancelled());
        if cancelled_before_publish {
            self.session.cancel_questions_for(&agent_id);
            return Ok(pled_harness_types::QuestionAnswer::cancelled());
        }

        // The question goes into the transcript so the conversation shows what was
        // asked even after it is answered, and as an event so the client can put a
        // picker in front of the user.
        let agent_opt = owner;
        let item_seq = agent_opt
            .as_ref()
            .map(|a| {
                a.transcript
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .next_seq()
            })
            .unwrap_or(0);
        let item = pled_harness_types::TranscriptItem {
            seq: item_seq,
            agent: agent_id,
            ts_ms: question.created_at_ms,
            kind: pled_harness_types::TranscriptKind::Question {
                question: question.clone(),
                answer: None,
            },
        };
        if let Some(agent) = &agent_opt {
            agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(item.clone());
        }
        self.session
            .events
            .emit(pled_harness_types::Event::ItemAdded(item));
        self.session
            .events
            .emit(pled_harness_types::Event::QuestionAsked(question.clone()));
        self.session.emit_session_status();
        crate::hooks::notification(&self.session, &question.agent, None);

        // A client that goes away, or an agent that is stopped, drops the sender:
        // the call comes back cancelled rather than waiting for an answer that
        // will never arrive.
        match rx.await {
            Ok(answer) => Ok(answer),
            Err(_) => Ok(pled_harness_types::QuestionAnswer::cancelled()),
        }
    }
}
