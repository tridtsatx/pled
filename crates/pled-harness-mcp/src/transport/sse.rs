//! Minimal Server-Sent Events (SSE) parser for MCP Streamable HTTP.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

pub fn parse_sse_events(text: &str) -> Vec<SseEvent> {
    let mut events = Vec::new();
    let mut current_event = SseEvent::default();
    let mut current_data_lines: Vec<&str> = Vec::new();

    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if !current_data_lines.is_empty() || current_event.event.is_some() {
                current_event.data = current_data_lines.join("\n");
                events.push(current_event);
                current_event = SseEvent::default();
                current_data_lines.clear();
            }
        } else if line.starts_with(':') {
            // SSE comment: ignored
            continue;
        } else if let Some(rest) = line.strip_prefix("data:") {
            let data = rest.strip_prefix(' ').unwrap_or(rest);
            current_data_lines.push(data);
        } else if let Some(rest) = line.strip_prefix("event:") {
            let ev = rest.strip_prefix(' ').unwrap_or(rest);
            current_event.event = Some(ev.to_string());
        } else if let Some(rest) = line.strip_prefix("id:") {
            let id = rest.strip_prefix(' ').unwrap_or(rest);
            current_event.id = Some(id.to_string());
        }
    }

    if !current_data_lines.is_empty() || current_event.event.is_some() {
        current_event.data = current_data_lines.join("\n");
        events.push(current_event);
    }

    events
}

#[cfg(test)]
#[path = "sse_tests.rs"]
mod sse_tests;
