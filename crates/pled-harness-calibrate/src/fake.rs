//! A target that simulates a provider's prompt cache on tokio's virtual clock: whitespace
//! words are its tokens, so every scenario can be checked against a known answer.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{ContentBlock, Role, Usage};
use tokio::time::Instant;

use crate::history::short_hash;
use crate::target::{Probe, Reading, Reasoning, SendError, Target};

/// Where a request may resume after its history changed.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// At the exact token of the change.
    Exact,
    /// At the last whole step before the change.
    Step(u64),
    /// Only where an earlier request (or the system prompt) ended.
    Breakpoints,
    /// At the last multiple of a large block.
    Coarse(u64),
    /// Every other request reads nothing.
    Flaky,
}

/// What it does with the reasoning of earlier replies.
#[derive(Clone, Copy, Debug)]
pub enum Reasons {
    /// Replies carry no reasoning.
    Never,
    /// Reasoning is sent and counted; edits are fine.
    Counted,
    /// Reasoning is accepted and ignored.
    Dropped,
    /// A reply's reasoning is bound to the history before it (a signature): editing earlier
    /// text with the reasoning kept is rejected.
    Bound,
    /// Every assistant message must carry its reasoning.
    Required,
}

struct Entry {
    tokens: Vec<u64>,
    touched: Instant,
    points: Vec<usize>,
}

pub struct FakeCache {
    pub shape: Shape,
    pub ttl: Duration,
    pub min_cacheable: u64,
    pub prefill_tps: f64,
    pub reasons: Reasons,
    entries: Mutex<Vec<Entry>>,
    requests: Mutex<u64>,
}

impl FakeCache {
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            ttl: Duration::from_secs(300),
            min_cacheable: 512,
            prefill_tps: 20_000.0,
            reasons: Reasons::Never,
            entries: Mutex::new(Vec::new()),
            requests: Mutex::new(0),
        }
    }

    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    pub fn with_reasons(mut self, reasons: Reasons) -> Self {
        self.reasons = reasons;
        self
    }
}

fn words(text: &str, out: &mut Vec<u64>) {
    out.extend(text.split_whitespace().map(short_hash));
}

/// The request as tokens; `counted` decides whether reasoning blocks are part of it. Returns
/// the system prompt's length too.
fn tokenize(probe: &Probe, counted: bool) -> (Vec<u64>, usize) {
    let mut out = Vec::new();
    words(&probe.system, &mut out);
    let system = out.len();
    for m in &probe.messages {
        out.push(short_hash(&format!("{:?}", m.role)));
        for block in &m.content {
            match block {
                ContentBlock::Text { text } => words(text, &mut out),
                ContentBlock::Reasoning { text, .. } if counted => words(text, &mut out),
                ContentBlock::Reasoning { .. }
                | ContentBlock::ToolUse { .. }
                | ContentBlock::ToolResult { .. }
                | ContentBlock::Image { .. } => {}
            }
        }
    }
    (out, system)
}

fn prefix_hash(probe: &Probe, upto: usize) -> u64 {
    let mut shorter = probe.clone();
    shorter.messages.truncate(upto);
    short_hash(&format!(
        "{}{:?}",
        shorter.system,
        shorter
            .messages
            .iter()
            .map(|m| &m.content)
            .collect::<Vec<_>>()
    ))
}

fn common(a: &[u64], b: &[u64]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

impl FakeCache {
    /// Rejects a history the simulated provider would refuse.
    fn check(&self, probe: &Probe) -> Result<(), SendError> {
        for (i, m) in probe.messages.iter().enumerate() {
            if m.role != Role::Assistant {
                continue;
            }
            let reasoning = m.content.iter().find_map(|b| match b {
                ContentBlock::Reasoning { signature, .. } => Some(signature.clone()),
                ContentBlock::Text { .. }
                | ContentBlock::ToolUse { .. }
                | ContentBlock::ToolResult { .. }
                | ContentBlock::Image { .. } => None,
            });
            match self.reasons {
                Reasons::Required => {
                    if reasoning.is_none() && probe.effort.is_some() {
                        return Err(SendError::Rejected {
                            status: 400,
                            message: "the reasoning of every assistant message must be passed back"
                                .into(),
                        });
                    }
                }
                Reasons::Bound => {
                    if let Some(Some(sig)) = reasoning
                        && sig != format!("sig-{:x}", prefix_hash(probe, i))
                    {
                        return Err(SendError::Rejected {
                            status: 400,
                            message: "invalid signature in thinking block".into(),
                        });
                    }
                }
                Reasons::Never | Reasons::Counted | Reasons::Dropped => {}
            }
        }
        Ok(())
    }

    fn read(&self, entries: &[Entry], tokens: &[u64], now: Instant) -> usize {
        let mut requests = self.requests.lock().unwrap_or_else(|p| p.into_inner());
        *requests += 1;
        let live = entries
            .iter()
            .filter(|e| now.duration_since(e.touched) <= self.ttl);
        let best = |f: &dyn Fn(&Entry, usize) -> usize| {
            live.clone()
                .map(|e| f(e, common(&e.tokens, tokens)))
                .max()
                .unwrap_or(0)
        };
        let read = match self.shape {
            Shape::Exact => best(&|_, c| c),
            Shape::Step(s) => best(&|_, c| c / s as usize * s as usize),
            Shape::Coarse(b) => best(&|_, c| c / b as usize * b as usize),
            Shape::Breakpoints => best(&|e, c| {
                e.points
                    .iter()
                    .copied()
                    .filter(|p| *p <= c)
                    .max()
                    .unwrap_or(0)
            }),
            Shape::Flaky if requests.is_multiple_of(2) => 0,
            Shape::Flaky => best(&|_, c| c),
        };
        if (read as u64) < self.min_cacheable {
            0
        } else {
            read
        }
    }
}

#[async_trait]
impl Target for FakeCache {
    fn label(&self) -> String {
        "fake/cache".to_string()
    }

    fn can_cut(&self) -> bool {
        true
    }

    async fn send(&self, probe: &Probe) -> Result<Reading, SendError> {
        self.check(probe)?;
        let counted = matches!(
            self.reasons,
            Reasons::Counted | Reasons::Bound | Reasons::Required
        );
        let (tokens, system) = tokenize(probe, counted);
        let now = Instant::now();
        let read = {
            let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            let read = self.read(&entries, &tokens, now);
            entries.retain(|e| now.duration_since(e.touched) <= self.ttl);
            for e in entries.iter_mut() {
                if common(&e.tokens, &tokens) > 0 && read > 0 {
                    e.touched = now;
                }
            }
            entries.push(Entry {
                points: vec![system, tokens.len()],
                tokens: tokens.clone(),
                touched: now,
            });
            let excess = entries.len().saturating_sub(64);
            entries.drain(..excess);
            read
        };
        let uncached = (tokens.len() - read) as f64;
        let wait = Duration::from_secs_f64(0.2 + uncached / self.prefill_tps);
        tokio::time::sleep(wait).await;
        let reasoning = match self.reasons {
            Reasons::Never => None,
            Reasons::Counted | Reasons::Dropped | Reasons::Bound | Reasons::Required => {
                probe.effort.is_some().then(|| Reasoning {
                    text: "so think about it carefully ".repeat(8),
                    signature: Some(format!(
                        "sig-{:x}",
                        prefix_hash(probe, probe.messages.len())
                    )),
                })
            }
        };
        Ok(Reading {
            usage: Usage {
                input_tokens: tokens.len() as u64,
                output_tokens: 4,
                cache_read_tokens: read as u64,
                cache_write_tokens: tokens.len() as u64 - read as u64,
                ..Usage::default()
            },
            ttft_ms: Some(wait.as_millis() as u64),
            total_ms: wait.as_millis() as u64,
            text: "OK".to_string(),
            reasoning,
        })
    }
}
