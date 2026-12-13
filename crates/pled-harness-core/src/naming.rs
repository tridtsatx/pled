//! Session title generation (spec §18.4): one short request after the first reply.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use pled_harness_provider::Provider;
use pled_harness_types::{ModelRoute, SessionId, Usage};
use tokio_util::sync::CancellationToken;

use crate::session::Session;
use crate::session_usage::{SideRequest, update_snapshot};

/// Sessions with a title request in flight. Cap: one entry per session with a pending
/// title. Invalidation: the entry is removed when its `TitleGuard` drops (title applied,
/// request failed, or task aborted). Owner: this module.
static TITLE_PENDING: LazyLock<Mutex<HashMap<SessionId, PendingTitle>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Default)]
struct PendingTitle {
    cancel: CancellationToken,
    done: CancellationToken,
}

/// Proof that this caller is the only title request for its session.
struct TitleGuard(SessionId, PendingTitle);

impl Drop for TitleGuard {
    fn drop(&mut self) {
        TITLE_PENDING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
        self.1.done.cancel();
    }
}

/// Claim the right to request a title for `session`; `None` when one is already in flight.
fn begin_title(session: &SessionId) -> Option<TitleGuard> {
    let mut pending = TITLE_PENDING.lock().unwrap_or_else(|p| p.into_inner());
    if pending.contains_key(session) {
        return None;
    }
    let task = PendingTitle::default();
    pending.insert(session.clone(), task.clone());
    Some(TitleGuard(session.clone(), task))
}

/// Stop network work, but let any usage already received reach the store before resume.
pub(crate) async fn drain_title(session: &SessionId) {
    let task = TITLE_PENDING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(session)
        .cloned();
    if let Some(task) = task {
        task.cancel.cancel();
        task.done.cancelled().await;
    }
}

/// Name `session` with a generated title. The store write comes first and
/// is an `UPDATE … WHERE name IS NULL` (`Store::set_generated_title`), never
/// the upsert `Session::touch` does: a title that lands after the session
/// was deleted cannot bring its row back, and a `RenameSession` that landed
/// while the title was generated wins in the store as in memory. A closed
/// session is not written at all.
pub(crate) async fn apply_title(session: &crate::session::Session, title: String) {
    if session.closed.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let now = pled_harness_types::now_ms();
    match session
        .store
        .set_generated_title(&session.id, &title, now)
        .await
    {
        Ok(true) => {}
        Ok(false) => return,
        Err(error) => {
            log::warn!("could not store the title of {}: {error}", session.id);
            return;
        }
    }
    let meta = {
        let mut meta = session.meta.write().unwrap_or_else(|p| p.into_inner());
        if meta.name.is_some() {
            return;
        }
        meta.name = Some(title);
        meta.updated_at_ms = now;
        meta.clone()
    };
    session
        .events
        .emit(pled_harness_types::Event::SessionUpdated(meta));
}

const MAX_TITLE_CHARS: usize = 48;
const MAX_PROMPT_TITLE_WORDS: usize = 6;

/// Derive a short fallback title from the first user prompt (up to a few words,
/// capped at [`MAX_TITLE_CHARS`]) when no model completion is available.
pub fn title_from_prompt(first_prompt: &str) -> Option<String> {
    let line = first_prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let stripped = line.trim_start_matches(['#', '>']).trim_start();
    let stripped = stripped
        .strip_prefix("- ")
        .or_else(|| stripped.strip_prefix("* "))
        .unwrap_or(stripped)
        .trim();

    let mut words = Vec::with_capacity(MAX_PROMPT_TITLE_WORDS);
    let mut total_chars = 0usize;
    for word in stripped.split_whitespace().take(MAX_PROMPT_TITLE_WORDS) {
        let word_chars = word.chars().count();
        let added = if words.is_empty() {
            word_chars
        } else {
            word_chars + 1
        };
        if total_chars + added > MAX_TITLE_CHARS {
            break;
        }
        words.push(word);
        total_chars += added;
    }

    let candidate = if words.is_empty() {
        stripped
            .split_whitespace()
            .next()
            .map(|w| w.chars().take(MAX_TITLE_CHARS).collect::<String>())
            .unwrap_or_default()
    } else {
        words.join(" ")
    };
    clean_title(&candidate)
}

// Bound each half separately: a long prompt must not crowd out the answer.
fn excerpt(text: &str) -> &str {
    &text[..text.floor_char_boundary(2048)]
}

async fn generate_title(
    session: &Session,
    cancel: &CancellationToken,
    provider: &dyn Provider,
    model: &str,
    first_prompt: &str,
    first_answer: &str,
) -> Option<String> {
    let active = ModelRoute::new(provider.id(), model);
    let preferred = match session.config.session.title_model.as_deref().map(str::trim) {
        Some(configured) if !configured.is_empty() => session.providers.parse_route(configured),
        _ => session.role_route(session.config.roles.title, &active, None, &|_| true),
    };
    if let Some(route) = preferred
        && let Some(title) =
            generate_title_http(session, cancel, route, first_prompt, first_answer).await
    {
        return Some(title);
    }

    if provider.loop_transport().is_some() {
        return title_from_prompt(first_prompt);
    }
    generate_title_http(session, cancel, active, first_prompt, first_answer).await
}

/// Claim the title slot for the session's first main-agent reply and spawn a
/// background task to generate and apply the session title.
pub(crate) fn maybe_spawn_title(
    session: &Arc<crate::session::Session>,
    agent: &crate::agent::Agent,
    provider: &Arc<dyn Provider>,
    active_model: &str,
    first_answer: &str,
) {
    if !agent.id().is_main() || first_answer.is_empty() {
        return;
    }
    let meta = session.meta.read().unwrap_or_else(|p| p.into_inner());
    let Some(prompt) = meta.first_prompt.as_deref().filter(|_| meta.name.is_none()) else {
        return;
    };
    let Some(title_guard) = begin_title(&session.id) else {
        return;
    };
    let first_prompt = excerpt(prompt).to_owned();
    drop(meta);
    let first_answer = excerpt(first_answer).to_owned();
    let session = Arc::clone(session);
    let provider = Arc::clone(provider);
    let active_model = active_model.to_owned();
    tokio::spawn(async move {
        if let Some(title) = generate_title(
            &session,
            &title_guard.1.cancel,
            provider.as_ref(),
            &active_model,
            &first_prompt,
            &first_answer,
        )
        .await
        {
            apply_title(&session, title).await;
        }
    });
}

async fn generate_title_http(
    session: &Session,
    cancel: &CancellationToken,
    mut route: ModelRoute,
    first_prompt: &str,
    first_answer: &str,
) -> Option<String> {
    use futures::StreamExt;
    use pled_harness_provider::CompletionRequest;
    use pled_harness_types::{Message, StreamEvent};

    let provider = cancel
        .run_until_cancelled(session.resolve_model(&route))
        .await?
        .ok()?;
    if provider.loop_transport().is_some()
        || session.closed.load(std::sync::atomic::Ordering::SeqCst)
    {
        return None;
    }
    // A configured provider fallback keeps the model, not the tariff.
    if route.provider != provider.id() {
        route.provider = provider.id().to_owned();
    }
    let main = session.main_agent()?;

    let system_static = "Generate a concise 3-6 word title summarizing the conversation in the language of the user's prompt. Reply with ONLY the title, no quotation marks, no punctuation at the end, no extra words.".to_string();
    let prompt_user = format!("User: {first_prompt}\n\nAssistant: {first_answer}");
    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: route.model.clone(),
        system_static,
        system_dynamic: String::new(),
        messages: vec![Arc::new(Message::user(prompt_user))],
        tools: Vec::new(),
        // Low effort and no output cap: a reasoning model spends a small cap on
        // thinking and returns nothing.
        effort: Some(pled_harness_types::Effort::Low),
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };

    let attribution = crate::analyze::RequestAttribution::from_request(
        &req.system_static,
        &req.system_dynamic,
        &req.tools,
        &req.messages,
    );
    let started = std::time::Instant::now();
    let mut stream = match cancel.run_until_cancelled(provider.complete(req)).await? {
        Ok(s) => s,
        Err(e) => {
            log::warn!("title generation failed: {e}");
            return None;
        }
    };
    let mut title_acc = String::new();
    let mut usage = Usage::default();
    let mut failed = false;
    while let Some(Some(event_res)) = cancel.run_until_cancelled(stream.next()).await {
        match event_res {
            Ok(StreamEvent::Usage(snapshot)) => update_snapshot(&mut usage, snapshot),
            Ok(StreamEvent::TextDelta { text }) => {
                // Keep draining for usage even if the answer cannot be a title.
                if title_acc.len().saturating_add(text.len()) > 1024 {
                    failed = true;
                } else if !failed {
                    title_acc.push_str(&text);
                }
            }
            Ok(
                StreamEvent::MessageStart { .. }
                | StreamEvent::ReasoningDelta { .. }
                | StreamEvent::ReasoningSignature { .. }
                | StreamEvent::ToolCallStart { .. }
                | StreamEvent::ToolCallArgsDelta { .. }
                | StreamEvent::MessageEnd { .. },
            ) => {}
            Err(e) => {
                log::warn!("title generation stream failed: {e}");
                failed = true;
                break;
            }
        }
    }
    session
        .record_side_request(
            &main,
            &route,
            usage,
            SideRequest::Title(attribution),
            crate::measurements::Observation::reported(started.elapsed()),
        )
        .await;
    if failed || cancel.is_cancelled() {
        None
    } else {
        clean_title(&title_acc)
    }
}

/// Trim quotes/periods, collapse whitespace, cap at 48 chars.
pub fn clean_title(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() || cleaned.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    Some(cleaned)
}

#[cfg(test)]
#[path = "naming_tests.rs"]
mod tests;
