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
#[path = "questions_tests.rs"]
mod questions_tests;
