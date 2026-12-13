//! Plaintext reasoning on Chat Completions. This is separate from the effort
//! dial: a gateway can return thinking without accepting `reasoning_effort`.

use pled_harness_types::{ContentBlock, Message, MessageKind, ModelConfig, Role};
use serde_json::Value;

use super::OpenAiCompat;
use crate::CompletionRequest;
use crate::compat::{PLACEHOLDER, ReasoningHistory};

/// Per assistant message, not a sliding budget: appending steps must never
/// evict or shorten reasoning already in the prompt cache.
const MAX_REASONING_BYTES: usize = 128 * 1024;

// Match the bare model on every gateway. Only a documented endpoint override
// changes the family's defaults; the endpoint still chooses the wire field.
const DEEPSEEK_WITH_TOOLS: &[&str] = &[
    "deepseek-v4",
    "deepseek-flash",
    "deepseek-reasoner",
    "deepseek-v3.2",
    "deepseek.v3.2",
];
const KIMI_PRESERVED: &[&str] = &["kimi-k2.7-code", "kimi-k3"];
const GLM_PRESERVED: &[&str] = &["glm-5.4", "glm-5p4", "zai-glm-5.4"];
const QWEN_PRESERVED: &[&str] = &["qwen3.8", "qwen-3.8", "qwen4"];
const INTERLEAVED: &[&str] = &[
    "minimax-m",
    "step-5",
    "inkling",
    "mimo-v2.5",
    // Later Seed snapshots use encrypted_content, not the visible summary.
    "doubao-seed-2-0-pro-260215",
    "doubao-seed-2-0-lite-260215",
];

#[derive(Clone, Copy)]
enum Required {
    Never,
    ToolCalls,
    All,
}

#[derive(Clone, Copy)]
pub(super) struct Replay {
    pub field: &'static str,
    history: bool,
    required: Required,
    pub empty_content: bool,
}

impl OpenAiCompat {
    pub(super) fn replay_for(
        &self,
        model: &str,
        model_cfg: Option<&ModelConfig>,
        with_tools: bool,
    ) -> Option<Replay> {
        use ReasoningHistory::*;

        let endpoint = self.compat.reasoning_history;
        let extra = self.cfg.extra_body.as_ref().unwrap_or(&Value::Null);
        let enabled = model_cfg.and_then(|m| m.reasoning).or(self.cfg.reasoning);
        if !self.cfg.compat.sends_thinking_for(enabled.unwrap_or(true))
            || extra["model"].as_str().is_some_and(|id| id != model)
            || extra["thinking"]["type"] == "disabled"
            || extra["enable_thinking"] == false
            || matches!(
                extra["reasoning_effort"].as_str(),
                Some("none" | "no_think")
            )
            || extra["reasoning"]["enabled"] == false
            || extra["reasoning"]["effort"] == "none"
            || extra["reasoning_history"] == "disabled"
        {
            return None;
        }
        let with_tools = extra.get("tools").map_or(with_tools, |value| {
            value.as_array().is_some_and(|tools| !tools.is_empty())
        });
        let id = model.rsplit('/').next()?.to_ascii_lowercase();
        let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| id.starts_with(prefix));
        let mut replay = Replay {
            field: if matches!(endpoint, OpenRouter | Cerebras) {
                "reasoning"
            } else {
                "reasoning_content"
            },
            history: false,
            required: Required::Never,
            empty_content: false,
        };
        if starts(DEEPSEEK_WITH_TOOLS) {
            // api-docs.deepseek.com/guides/thinking_mode: tools require every
            // assistant's reasoning, including final answers. Otherwise it is ignored.
            replay.history = true;
            replay.required = Required::All;
            return with_tools.then_some(replay);
        }
        if starts(&["kimi-k2.", "kimi-k2-thinking", "kimi-k3", "kimi-for-"]) {
            if matches!(endpoint, Moonshot | OpenCode) {
                replay.required = Required::ToolCalls;
            }
            let preserved = starts(KIMI_PRESERVED);
            replay.history = if endpoint == Alibaba && model.starts_with("kimi/") {
                // QwenCloud's separate Moonshot passthrough defaults K3.1 Pro off.
                extra["preserve_thinking"]
                    .as_bool()
                    .unwrap_or(preserved && !id.starts_with("kimi-k3.1-pro"))
            } else {
                preserved
                    || extra["thinking"]["keep"] == "all"
                    || extra["preserve_thinking"] == true
            };
        } else if starts(&["glm-4.5", "glm-4.6", "glm-4.7", "glm-5", "zai-glm-5"]) {
            // Z.AI defaults to preserved thinking on the coding plan and from 5.4
            // on the standard endpoint. DashScope uses a top-level switch instead.
            let default = starts(GLM_PRESERVED)
                || (endpoint == Zai && self.cfg.base_url.contains("/coding/"))
                || (endpoint == Alibaba && id.starts_with("glm-5") && !id.starts_with("glm-5.3"))
                || endpoint == Cerebras;
            let clear = if matches!(endpoint, Alibaba | Cerebras) {
                extra["clear_thinking"].as_bool()
            } else {
                extra["thinking"]["clear_thinking"]
                    .as_bool()
                    .or_else(|| extra["clear_thinking"].as_bool())
            };
            replay.history = clear.map_or(default, |clear| !clear);
        } else if starts(QWEN_PRESERVED)
            || starts(&["qwen3.5", "qwen3.6", "qwen3.7", "qwen3-max-thinking"])
        {
            replay.history = if endpoint == Cerebras {
                extra["clear_thinking"] != true
            } else {
                extra["preserve_thinking"]
                    .as_bool()
                    .unwrap_or_else(|| starts(QWEN_PRESERVED))
            };
        } else if id.starts_with("mimo-v2.6") {
            // MiMo rejects missing reasoning on historical tool calls (HTTP 400).
            replay.history = true;
            if endpoint == ByModel {
                replay.required = Required::ToolCalls;
            }
        } else if matches!(id.as_str(), "hy3" | "hy4" | "hy4-flash" | "hy4-preview") {
            replay.history = extra["preserved_thinking"].as_bool().unwrap_or(with_tools);
        } else if id == "trinity-large-thinking" {
            replay.empty_content = true;
        } else if !(starts(INTERLEAVED)
            || (id.starts_with("gpt-oss") && matches!(endpoint, OpenRouter | Cerebras)))
        {
            // An output field alone does not establish an input contract.
            return None;
        }
        if endpoint == Fireworks
            && let Some(mode) = extra["reasoning_history"].as_str()
        {
            replay.history = mode == "preserved";
        }
        Some(replay)
    }
}

impl Replay {
    pub fn start(self, req: &CompletionRequest) -> usize {
        if self.history {
            return 0;
        }
        // Injected notices and state updates also use role=user on the wire.
        req.messages
            .iter()
            .rposition(|m| m.role == Role::User && m.meta.kind == MessageKind::Normal)
            .map_or(0, |i| i + 1)
    }

    pub fn text(
        self,
        msg: &Message,
        provider: &str,
        model: &str,
        eligible: bool,
        tool_call: bool,
    ) -> Option<String> {
        if eligible
            && (self.history || tool_call)
            && msg
                .meta
                .reasoning_route
                .as_deref()
                .is_some_and(|route| route.provider == provider && route.model == model)
            && let Some(text) = complete_reasoning(msg)
        {
            return Some(text);
        }
        let required = match self.required {
            Required::Never => false,
            Required::ToolCalls => tool_call,
            Required::All => true,
        };
        required.then(|| PLACEHOLDER.to_string())
    }
}

/// A truncated trace is not the model's original response. Check all blocks
/// before allocating; oversized messages follow the missing-text policy.
fn complete_reasoning(msg: &Message) -> Option<String> {
    let parts = msg.content.iter().filter_map(|block| {
        if let ContentBlock::Reasoning {
            text,
            signature: None,
        } = block
        {
            Some(text.as_str())
        } else {
            None
        }
    });
    let bytes = parts.clone().map(str::len).sum::<usize>();
    if bytes == 0 || bytes > MAX_REASONING_BYTES {
        return None;
    }
    let mut text = String::with_capacity(bytes);
    text.extend(parts);
    Some(text)
}
