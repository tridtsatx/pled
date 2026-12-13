//! Provider wire compatibility and tool filtering.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How the reasoning/thinking channel is expressed on the wire. `Auto` is the
/// historical behaviour — send `reasoning_effort` when the model is flagged as
/// a reasoning model — and stays the default so an unset axis changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingMode {
    /// Follow the existing `reasoning` flag / model heuristic.
    #[default]
    Auto,
    /// Send the effort field even for a model not flagged as reasoning.
    Always,
    /// Never send it, even for a reasoning model.
    Never,
}

impl ThinkingMode {
    /// Whether the effort field is sent for a model whose reasoning flag
    /// resolved to `reasoning`.
    pub fn sends_for_reasoning_model(self, reasoning: bool) -> bool {
        match self {
            Self::Auto => reasoning,
            Self::Always => true,
            Self::Never => false,
        }
    }
}

/// Whether file mutations are offered to the model as one `apply_patch` tool
/// (what the GPT-5 family expects) or as Pled Harness's separate `edit`/`write`/
/// `multi_edit` trio. `Keep` is the default and the current behaviour.
///
/// There is deliberately no `ApplyPatch` variant yet. Advertising a tool name
/// Pled Harness cannot dispatch would make the model emit calls that come back as
/// `unknown tool`, so the axis stops at what is actually implementable: keep
/// the real tools, or offer no way to write files at all. Collapsing the trio
/// becomes a variant once the dispatcher can parse a unified diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyPatchToolType {
    /// Advertise the tools Pled Harness actually has.
    #[default]
    Keep,
    /// Hide the mutation tools entirely (the model gets no way to write files).
    None,
}

/// Tool names that mutate the working tree, i.e. the ones [`ApplyPatchToolType`]
/// governs.
pub const MUTATION_TOOLS: &[&str] = &["edit", "write", "multi_edit"];

/// Whether the provider's server-side search tool is exposed to the model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSearchToolType {
    /// Advertise Pled Harness's own `websearch` tool and nothing else (default).
    #[default]
    Native,
    /// Drop Pled Harness's `websearch` and let the provider's built-in search run.
    Provider,
    /// Neither.
    Disabled,
}

/// What the provider accepts in a tool-result message. `Text` is the default and
/// matches what Pled Harness sends today (the rendered text, not the raw block).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolResultMode {
    #[default]
    Text,
    /// Also inline the structured payload as JSON next to the text.
    TextWithJson,
}

/// How image blocks are put on the wire. `DataUrl` is the current behaviour
/// (inline base64 `image_url` parts); `TextOnly` degrades every image to its
/// placeholder, which is the safe setting for a provider that silently
/// mis-renders an unexpected part type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageTransport {
    #[default]
    DataUrl,
    TextOnly,
}

/// Typed compatibility axes — a closed set, not a `BTreeMap<String, bool>`:
/// every axis is a value Pled Harness acts on, each one defaults to what Pled Harness
/// already did when the axis is absent, and `deny_unknown_fields` makes a typo
/// in a compat key a load-time error instead of a silently ignored setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderCompat {
    /// Default [`ThinkingMode::Auto`] — `reasoning_effort` goes out exactly when
    /// the model is flagged as reasoning (config, model entry, or heuristic).
    pub thinking_mode: ThinkingMode,
    /// Default [`ApplyPatchToolType::Keep`] — `edit`/`write`/`multi_edit` are
    /// advertised unchanged.
    pub apply_patch_tool_type: ApplyPatchToolType,
    /// Default [`WebSearchToolType::Native`] — Pled Harness's own `websearch` tool.
    pub web_search_tool_type: WebSearchToolType,
    /// Default [`ToolResultMode::Text`] — the rendered text only.
    pub tool_result_mode: ToolResultMode,
    /// Default [`ImageTransport::DataUrl`] — inline base64 image parts.
    pub image_transport: ImageTransport,
    /// Default `false` — `max_tokens` is sent whenever the turn carries a cap.
    pub omit_max_output_tokens: bool,
}

impl ProviderCompat {
    /// Whether a `max_output_tokens` cap from the turn reaches the wire.
    pub fn sends_max_output_tokens(&self) -> bool {
        !self.omit_max_output_tokens
    }

    /// Whether the effort/thinking field is sent for a model whose reasoning
    /// flag resolved to `reasoning`.
    pub fn sends_thinking_for(&self, reasoning: bool) -> bool {
        self.thinking_mode.sends_for_reasoning_model(reasoning)
    }

    /// The wire tool list: the entry tools filtered by this provider's axes.
    /// Empty when the model gets no tools at all.
    ///
    /// `Native` keeps Pled Harness's `websearch` (today's behaviour); `Provider`
    /// drops it because the gateway runs its own search and Pled Harness's tool only
    /// costs the model a round trip for the same answer; `Disabled` drops it
    /// too, and is the honest setting for a provider that has no search at all.
    /// [`ApplyPatchToolType::None`] likewise removes the file-mutation tools.
    pub fn wire_tools(&self, tools: &[crate::message::ToolDefinition]) -> Vec<WireTool> {
        if self.web_search_tool_type != WebSearchToolType::Native
            && tools.iter().any(|t| t.name == "websearch")
        {
            return self
                .non_mutation_tools(tools)
                .into_iter()
                .filter(|t| t.name != "websearch")
                .collect();
        }
        self.non_mutation_tools(tools)
    }

    fn non_mutation_tools(
        &self,
        tools: &[crate::message::ToolDefinition],
    ) -> Vec<crate::message::ToolDefinition> {
        if self.apply_patch_tool_type == ApplyPatchToolType::None {
            return tools
                .iter()
                .filter(|t| !MUTATION_TOOLS.contains(&t.name.as_str()))
                .cloned()
                .collect();
        }
        tools.to_vec()
    }
}

/// One entry of a wire tool list: a real tool definition that survived the
/// provider's compatibility filtering.
pub type WireTool = crate::message::ToolDefinition;

/// JSON schema of the synthetic `apply_patch` tool: one unified diff. Chosen
/// to match the shape the GPT-5 family is trained on. Kept next to the axis
/// that will use it, so adding the variant later is a single change.
#[allow(dead_code)]
pub fn apply_patch_input_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "patch": {
                "type": "string",
                "description": "A unified diff (the `---`/`+++` headers are optional) applied to the working tree.",
            }
        },
        "required": ["patch"],
    })
}
