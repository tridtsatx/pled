//! Reconnect needs the main and running agents first. Reports share a bounded
//! page, not the daemon's entire 8 MiB reply budget with the transcript.

use std::io::{self, Write};
use std::ops::Bound::{Excluded, Unbounded};

use pled_harness_types::state::{SUMMARY_MAX_CHARS, TITLE_MAX_CHARS};
use pled_harness_types::{AgentCursor, AgentId, AgentInfo, SNAPSHOT_MAX_AGENTS};

use super::Session;

const AGENT_PAGE_BYTES: usize = 256 * 1024;

#[derive(Default)]
struct JsonBytes(usize);

impl Write for JsonBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn card(mut info: AgentInfo) -> AgentInfo {
    // The full report belongs to the store and the parent, not the rail DTO.
    for (field, limit) in [
        (&mut info.summary, SUMMARY_MAX_CHARS),
        (&mut info.error, SUMMARY_MAX_CHARS),
        (&mut info.activity, TITLE_MAX_CHARS),
    ] {
        if let Some(text) = field
            && let Some((end, _)) = text.char_indices().nth(limit)
        {
            text.truncate(end);
        }
    }
    info
}

impl Session {
    pub(crate) fn agent_page(
        &self,
        after: Option<&AgentCursor>,
    ) -> (Vec<AgentInfo>, Option<AgentCursor>) {
        let agents = self.agents.read().unwrap_or_else(|p| p.into_inner());
        let mut page = Vec::new();
        if after.is_none()
            && let Some(main) = agents.get(&AgentId::main())
        {
            page.push(card(main.info()));
        }
        let mut bytes = JsonBytes::default();
        // AgentInfo contains only infallibly JSON-serializable fields. Count
        // escaped bytes without allocating a second copy of the page.
        if let Err(error) = serde_json::to_writer(&mut bytes, &page) {
            log::error!("cannot size main card: {error}");
        }
        for live in [true, false] {
            if live && after.is_some_and(|cursor| !cursor.live) {
                continue;
            }
            let end = after
                .filter(|cursor| cursor.live == live)
                .map_or(Unbounded, |cursor| Excluded(&cursor.id));
            for (id, agent) in agents.range::<AgentId, _>((Unbounded, end)).rev() {
                let info = agent.info.read().unwrap_or_else(|p| p.into_inner());
                if id.is_main() || info.status.is_live() != live {
                    continue;
                }
                if page.len() < SNAPSHOT_MAX_AGENTS {
                    let info = card(info.clone());
                    bytes.0 += 1; // array separator
                    if let Err(error) = serde_json::to_writer(&mut bytes, &info) {
                        log::error!("cannot size agent card {id}: {error}");
                    }
                    if bytes.0 <= AGENT_PAGE_BYTES {
                        page.push(info);
                        continue;
                    }
                }
                let next = page.last().map(|last| AgentCursor {
                    live: last.status.is_live(),
                    id: last.id.clone(),
                });
                return (page, next);
            }
        }
        (page, None)
    }
}
