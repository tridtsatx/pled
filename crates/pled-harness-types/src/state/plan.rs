//! Session plan items and progress accounting.

use serde::{Deserialize, Serialize};

use super::limits::{
    ID_MAX_CHARS, LimitError, PLAN_MAX_ITEMS, TEXT_MAX_CHARS, check_chars, check_count,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Pending,
    Active,
    Done,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanItem {
    pub id: String,
    pub content: String,
    pub status: PlanStatus,
    /// 0..=100, only meaningful for the active item and only when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub version: u64,
    pub items: Vec<PlanItem>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Items that count (cancelled excluded).
    pub fn counted(&self) -> impl Iterator<Item = &PlanItem> {
        self.items
            .iter()
            .filter(|item| item.status != PlanStatus::Cancelled)
    }

    pub fn total(&self) -> usize {
        self.counted().count()
    }

    pub fn done(&self) -> usize {
        self.counted()
            .filter(|item| item.status == PlanStatus::Done)
            .count()
    }

    pub fn active(&self) -> Option<&PlanItem> {
        self.items
            .iter()
            .find(|item| item.status == PlanStatus::Active)
    }

    /// Overall percent per the TUI spec: done = 100, pending = 0, active = its value
    /// or 50 when not reported; average over counted items.
    pub fn percent(&self) -> u8 {
        let total = self.total();
        if total == 0 {
            return 0;
        }
        let sum: u64 = self
            .counted()
            .map(|item| match item.status {
                PlanStatus::Done => 100,
                PlanStatus::Pending => 0,
                PlanStatus::Active => u64::from(item.progress.unwrap_or(50)),
                PlanStatus::Cancelled => 0,
            })
            .sum();
        let total = u64::try_from(total).unwrap_or(u64::MAX);
        (sum / total).min(100) as u8
    }

    pub fn is_complete(&self) -> bool {
        self.total() > 0 && self.done() == self.total()
    }

    /// Whether the plan is within the caps of the session DTOs.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_count("plan items", self.items.len(), PLAN_MAX_ITEMS)?;
        for item in &self.items {
            check_chars("plan item id", &item.id, ID_MAX_CHARS)?;
            check_chars("plan item content", &item.content, TEXT_MAX_CHARS)?;
        }
        Ok(())
    }
}
