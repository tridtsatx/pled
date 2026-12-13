//! Scan stored text before showing it to the model, not when saving it.

use pled_harness_memory::Entry;
use pled_harness_scan::scan;

use super::memory::format_age;

/// Characters of an entry's text shown per recall hit.
const HIT_TEXT_CHARS: usize = 600;

pub(super) fn format_hit(e: &Entry, now: i64) -> String {
    let mut head = format!(
        "[{}/{}] {} {}",
        e.scope.as_str(),
        e.kind.as_str(),
        e.id,
        scan(&e.title).text
    );
    head.push_str(&format!(" ({}", format_age(now - e.updated_ms)));
    if e.recall_count > 0 {
        head.push_str(&format!(", recalled {}x", e.recall_count));
    }
    if e.pinned {
        head.push_str(", pinned");
    }
    head.push(')');
    if !e.tags.is_empty() {
        head.push_str(&format!(" #{}", scan(&e.tags.join(" #")).text));
    }
    let (text, ellipsis) = match e.text.char_indices().nth(HIT_TEXT_CHARS) {
        Some((end, _)) => (&e.text[..end], "…"),
        None => (e.text.as_str(), ""),
    };
    format!(
        "{head}\n  {}{ellipsis}",
        scan(text).text.replace('\n', "\n  ")
    )
}
