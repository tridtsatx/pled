//! What a provider does with the reasoning of earlier replies when the history before them
//! changes (spec §3, "mid-history edits"): the model answers a few questions for real, so its
//! replies carry real reasoning (and signatures); then the same history is sent edited, and
//! with the reasoning removed.

use pled_harness_types::{ContentBlock, Effort, Message, Role};

use crate::measure::{MidEdit, Outcome};
use crate::scenarios::Ctx;
use crate::target::{Probe, SendError};

/// Room for the reasoning of a reply.
pub(crate) const MAX_OUTPUT_TOKENS: u32 = 2_048;
pub(crate) const QUESTIONS: [&str; 3] = [
    "Is 17 times 23 equal to 391? Work it out first, then answer yes or no.",
    "Is 29 times 31 equal to 898? Work it out first, then answer yes or no.",
    "Is 41 times 43 equal to 1763? Work it out first, then answer yes or no.",
];
const FINAL: &str = "And is 12 times 12 equal to 144? Work it out first, then answer yes or no.";

fn outcome(result: Result<crate::target::Reading, SendError>) -> Outcome {
    match result {
        Ok(r) => Outcome::Ok {
            input_tokens: r.usage.input_tokens,
        },
        Err(SendError::Rejected { status, message }) => Outcome::Rejected { status, message },
        Err(other) => Outcome::Failed {
            message: other.to_string(),
        },
    }
}

fn flip_text(message: &mut Message) {
    for block in &mut message.content {
        if let ContentBlock::Text { text } = block
            && let Some(first) = text.chars().next()
        {
            let new = if first == 'x' { 'q' } else { 'x' };
            text.replace_range(..first.len_utf8(), &new.to_string());
            return;
        }
    }
}

fn strip_reasoning(messages: &[Message]) -> Vec<Message> {
    messages
        .iter()
        .map(|m| {
            let mut m = m.clone();
            if m.role == Role::Assistant {
                m.content
                    .retain(|b| !matches!(b, ContentBlock::Reasoning { .. }));
            }
            m
        })
        .collect()
}

pub async fn run(ctx: &Ctx<'_>) -> Result<MidEdit, SendError> {
    // The system prompt stays equal across the variants: the edit is in the messages.
    let system = format!("Calibration {}. Think before you answer.", ctx.nonce("mid"));
    let with = |messages: Vec<Message>| Probe {
        system: system.clone(),
        messages,
        effort: Some(Effort::Medium),
        max_output_tokens: MAX_OUTPUT_TOKENS,
        cache_key: format!("cal-mid-{:x}", ctx.opts.run_seed),
    };

    let mut history: Vec<Message> = Vec::new();
    let mut reasoning_chars = 0u64;
    for (i, question) in QUESTIONS.iter().enumerate() {
        history.push(Message::user(*question));
        let reading = ctx
            .send(
                "mid-edit",
                &format!("real reply {}", i + 1),
                &with(history.clone()),
            )
            .await?;
        let mut content = Vec::new();
        if let Some(reasoning) = reading.reasoning {
            reasoning_chars += reasoning.text.len() as u64;
            content.push(ContentBlock::Reasoning {
                text: reasoning.text,
                signature: reasoning.signature,
            });
        }
        let text = if reading.text.trim().is_empty() {
            "yes".to_string()
        } else {
            reading.text
        };
        content.push(ContentBlock::Text { text });
        history.push(Message::new(Role::Assistant, content));
    }
    if reasoning_chars == 0 {
        return Ok(MidEdit::NoReasoning);
    }
    history.push(Message::user(FINAL));

    let baseline = outcome(
        ctx.send("mid-edit", "unchanged", &with(history.clone()))
            .await,
    );
    let mut edited_user = history.clone();
    flip_text(&mut edited_user[0]);
    let edit_user = outcome(
        ctx.send(
            "mid-edit",
            "user message edited, reasoning kept",
            &with(edited_user),
        )
        .await,
    );
    let mut edited_reply = history.clone();
    flip_text(&mut edited_reply[1]);
    let edit_reply = outcome(
        ctx.send(
            "mid-edit",
            "reply edited, reasoning kept",
            &with(edited_reply),
        )
        .await,
    );
    let stripped = outcome(
        ctx.send(
            "mid-edit",
            "reasoning removed",
            &with(strip_reasoning(&history)),
        )
        .await,
    );
    Ok(MidEdit::Measured {
        baseline,
        edit_user,
        edit_reply,
        stripped,
        reasoning_chars,
    })
}
