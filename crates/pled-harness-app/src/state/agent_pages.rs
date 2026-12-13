//! Only live overflow is fetched automatically. Completed reports added by
//! browsing have a bounded window, separate from the snapshot and event rows.

use std::collections::{HashSet, hash_map::Entry};

use pled_harness_types::{AgentCursor, AgentId, AgentInfo};

use super::RailState;

const BROWSED_CARDS: usize = 256;

#[derive(Default)]
pub(super) struct AgentPages {
    next: Option<AgentCursor>,
    token: u64,
    loading: bool,
    first: Option<AgentCursor>,
    evicted: bool,
    pub(super) browsed: HashSet<AgentId>,
}

impl RailState {
    pub fn replace_agents(&mut self, mut agents: Vec<AgentInfo>, next: Option<AgentCursor>) {
        // A resync can repeat a cursor in the same session. Never reuse the
        // previous request's token, even when the new snapshot looks identical.
        self.agent_pages = AgentPages {
            next,
            token: self.agent_pages.token,
            ..Default::default()
        };
        agents.sort_by_key(|agent| agent.started_at_ms);
        self.agents = agents;
        self.agents_changed();
        self.rebuild_agent_index();
        self.agent_turn_fences
            .retain(|id, _| self.agent_index.contains_key(id));
    }

    pub fn has_more_agents(&self) -> bool {
        self.agent_pages.next.is_some()
    }

    pub(crate) fn needs_live_agents(&self) -> bool {
        self.agent_pages
            .next
            .as_ref()
            .is_some_and(|cursor| cursor.live)
    }

    pub(crate) fn begin_agent_page(&mut self) -> Option<(AgentCursor, u64)> {
        let pages = &mut self.agent_pages;
        if pages.loading {
            return None;
        }
        let after = pages.next.clone()?;
        pages.token = pages.token.wrapping_add(1);
        pages.loading = true;
        Some((after, pages.token))
    }

    pub(crate) fn cancel_agent_page(&mut self) {
        self.agent_pages.loading = false;
    }

    pub(crate) fn finish_agent_page(&mut self, token: u64) -> bool {
        token == self.agent_pages.token && std::mem::take(&mut self.agent_pages.loading)
    }

    pub(crate) fn merge_agent_page(&mut self, agents: Vec<AgentInfo>, next: Option<AgentCursor>) {
        let browsing = !self.needs_live_agents();
        let pages = &mut self.agent_pages;
        if browsing && pages.first.is_none() {
            pages.first = pages.next.take();
        }
        if pages.browsed.len() + agents.len() > BROWSED_CARDS {
            self.agents
                .retain(|agent| !pages.browsed.contains(&agent.id));
            for id in pages.browsed.drain() {
                self.agent_index.remove(&id);
                self.agent_turn_fences.remove(&id);
            }
            pages.evicted = true;
        }
        // A later navigation can revisit evicted cards without a reconnect.
        pages.next = if pages.evicted && next.is_none() {
            pages.first.clone()
        } else {
            next
        };
        for info in agents {
            // An AgentUpdated event can overtake its page. Only fill holes.
            if let Entry::Vacant(slot) = self.agent_index.entry(info.id.clone()) {
                if browsing && !info.status.is_live() {
                    pages.browsed.insert(info.id.clone());
                }
                slot.insert(self.agents.len());
                self.agents.push(info);
            }
        }
        self.agents.sort_by_key(|agent| agent.started_at_ms);
        self.agents_changed();
        self.rebuild_agent_index();
    }
}
