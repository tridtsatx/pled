//! Unanswered questions, oldest first. The GUI owns answer drafts and selection.

use std::collections::VecDeque;

use pled_harness_types::{Question, QuestionId};

#[derive(Debug, Default)]
pub struct PendingQuestions {
    queue: VecDeque<Question>,
}

impl PendingQuestions {
    pub fn current(&self) -> Option<&Question> {
        self.queue.front()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// A `QuestionAsked` event. Never replaces what is already waiting —
    /// the old single-question overlay did that and orphaned the previous
    /// ask. A re-arriving id (reconnect replay) replaces its own entry so
    /// the queue cannot accumulate duplicates. Returns false when the new
    /// question is too malformed to present.
    pub fn push(&mut self, question: Question) -> bool {
        if question.question.trim().is_empty() || question.options.is_empty() {
            return false;
        }
        if let Some(slot) = self.queue.iter_mut().find(|q| q.id == question.id) {
            *slot = question;
            return true;
        }
        self.queue.push_back(question);
        true
    }

    /// A `QuestionResolved` event — or the optimistic local drop after the
    /// user answered here. Returns the question when it was waiting; `None`
    /// means a stale resolve for an id a reconnect already cleared.
    pub fn resolve(&mut self, id: &QuestionId) -> Option<Question> {
        let pos = self.queue.iter().position(|q| q.id == *id)?;
        self.queue.remove(pos)
    }

    /// A reconnect snapshot replaces the entire queue.
    pub fn replace(&mut self, questions: Vec<Question>) -> bool {
        self.queue = questions
            .into_iter()
            .filter(|q| !q.question.trim().is_empty() && !q.options.is_empty())
            .collect();
        !self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pled_harness_types::{
        AgentId, CallId, Question, QuestionId, QuestionOption, QuestionOrigin,
    };

    fn q(n: &str, text: &str) -> Question {
        Question::new(
            QuestionId::new(n),
            QuestionOrigin::new(AgentId::main(), "main", CallId::new(format!("call_{n}"))),
            "",
            text,
            vec![
                QuestionOption::new("a", "first"),
                QuestionOption::new("b", "second"),
            ],
            false,
            0,
        )
        .expect("question")
    }

    #[test]
    fn pushes_queue_up_instead_of_replacing() {
        let mut pq = PendingQuestions::default();
        assert!(pq.push(q("qst_1", "first?")));
        assert!(pq.push(q("qst_2", "second?")));
        assert_eq!(pq.len(), 2);
        assert_eq!(pq.current().map(|c| c.id.as_str()), Some("qst_1"));
    }

    #[test]
    fn resolving_the_first_question_exposes_the_next() {
        let mut pq = PendingQuestions::default();
        pq.push(q("qst_1", "a?"));
        pq.push(q("qst_2", "b?"));
        let gone = pq.resolve(&QuestionId::new("qst_1")).expect("was queued");
        assert_eq!(gone.question, "a?");
        assert_eq!(pq.len(), 1);
        assert_eq!(pq.current().map(|c| c.id.as_str()), Some("qst_2"));
        // A stale resolve does nothing.
        assert!(pq.resolve(&QuestionId::new("qst_99")).is_none());
    }

    #[test]
    fn a_replayed_ask_replaces_its_own_entry() {
        let mut pq = PendingQuestions::default();
        pq.push(q("qst_1", "old wording?"));
        pq.push(q("qst_2", "other?"));
        pq.push(q("qst_1", "new wording?"));
        assert_eq!(pq.len(), 2);
        assert_eq!(
            pq.current().map(|c| c.question.as_str()),
            Some("new wording?")
        );
    }

    #[test]
    fn reconnect_replaces_the_waiting_questions() {
        let mut pq = PendingQuestions::default();
        pq.push(q("qst_1", "a?"));
        assert!(pq.replace(vec![q("qst_2", "b?"), q("qst_3", "c?")]));
        assert_eq!(pq.current().map(|c| c.id.as_str()), Some("qst_2"));
        assert!(pq.resolve(&QuestionId::new("qst_1")).is_none());
    }

    #[test]
    fn malformed_questions_never_enter_the_queue() {
        let mut pq = PendingQuestions::default();
        let mut empty_opts = q("qst_1", "real?");
        empty_opts.options.clear();
        assert!(!pq.push(empty_opts));
        assert_eq!(pq.len(), 0);
    }
}
