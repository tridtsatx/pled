//! State queries for `Store`: agents, tasks, plans, usage, compaction.

mod agents;
mod compaction;
mod plans;
mod tasks;
mod usage;

pub use agents::{
    SpawnHistory, agent_restore, create_agent_with_history, detach_agent, list_agents,
    rollback_detach, set_agent_external_session, set_agent_stopped_by, upsert_agent,
};
pub use compaction::{CompactionRecord, load_compaction, record_compaction, save_compaction};
pub use plans::{load_plan, save_plan};
pub use tasks::{list_tasks, reassign_task_owner, upsert_task, upsert_task_checked};
pub use usage::{
    SessionUnbilledRoute, UsageEntry, add_usage, add_usage_for_turn, session_unbilled_routes,
    usage_totals,
};

pub(crate) use agents::agents_with_restore;
pub(crate) use tasks::task_status_to_str;
pub(crate) use usage::{insert_usage, usage_with_requests};
