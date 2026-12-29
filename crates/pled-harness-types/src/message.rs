//! Model-facing conversation history. This is the canonical form kept by the daemon
//! and persisted to SQLite; provider adapters translate it to their wire format and
//! the daemon translates it to [`crate::transcript::TranscriptItem`] for clients.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::CallId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    /// Tool results. One message per result, immediately after the assistant
    /// message that requested it (OpenAI shape; other adapters merge as needed).
    Tool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    /// Model reasoning. Never shown to the model as ordinary message text.
    Reasoning {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
    },
    ToolUse {
        id: CallId,
        name: String,
        input: Value,
    },
    ToolResult {
        call_id: CallId,
        content: String,
        #[serde(default)]
        is_error: bool,
    },
    /// An image attached to a message. Provider adapters encode it when the
    /// model supports vision; otherwise it degrades to a text placeholder
    /// ([`ImageSource::placeholder`]). In a `Role::Tool` message an `Image`
    /// block belongs to the tool result that precedes it.
    Image {
        source: ImageSource,
    },
}

/// Where the bytes of a [`ContentBlock::Image`] live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSource {
    /// Path on disk (temp paste file, `@`-ref target, …).
    Path(std::path::PathBuf),
    /// Raw bytes for providers that want inline data.
    Bytes { mime: String, data: Vec<u8> },
    /// Image uploaded via `Request::UploadChunk` (hash + mime + display name).
    /// Prepared into `ImageSource::Stored` by the daemon at admission.
    Upload {
        hash: String,
        mime: String,
        name: String,
    },
    /// Only metadata: the bytes are stored once, content-addressed by `hash`,
    /// in the image store (`pled-harness-image`) and loaded lazily by whoever needs
    /// pixels.
    Stored {
        /// `image/png` or `image/jpeg` (prepared images) and friends.
        mime: String,
        /// Lowercase hex SHA-256 of the stored bytes.
        hash: String,
        /// Where the image came from (file path), for placeholders and stubs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
}

/// Chars an image block counts toward `Message::char_len`. A vision model
/// charges roughly 1500 tokens per image regardless of file size; counting
/// serialized bytes (or zero for `Path`) would wreck the window estimate.
const IMAGE_ESTIMATE_CHARS: usize = 6_000;

impl ContentBlock {
    /// Block for a stored image.
    pub fn image(image: &crate::ImageRef) -> Self {
        ContentBlock::Image {
            source: ImageSource::stored(image),
        }
    }
}

impl ImageSource {
    /// Source for an image kept in the content-addressed image store.
    pub fn stored(image: &crate::ImageRef) -> Self {
        ImageSource::Stored {
            mime: image.mime.clone(),
            hash: image.hash.clone(),
            source_path: image.name.clone(),
            width: image.width,
            height: image.height,
        }
    }

    /// The store reference when this is a [`ImageSource::Stored`] image.
    pub fn image_ref(&self) -> Option<crate::ImageRef> {
        match self {
            ImageSource::Stored {
                mime,
                hash,
                source_path,
                width,
                height,
            } => Some(crate::ImageRef {
                hash: hash.clone(),
                mime: mime.clone(),
                width: *width,
                height: *height,
                name: source_path.clone(),
            }),
            ImageSource::Path(_) | ImageSource::Bytes { .. } | ImageSource::Upload { .. } => None,
        }
    }

    /// Chars this image counts toward `Message::char_len`: a fixed estimate
    /// (4 chars per token), never the payload size.
    pub fn estimate_chars(&self) -> usize {
        match self {
            ImageSource::Stored { width, height, .. } => {
                crate::estimate_image_tokens(*width, *height) as usize * 4
            }
            ImageSource::Path(_) | ImageSource::Bytes { .. } | ImageSource::Upload { .. } => {
                IMAGE_ESTIMATE_CHARS
            }
        }
    }

    /// Text stand-in for surfaces that cannot show images (transcript, search
    /// index, non-vision degrade). Mirrors the `[image file: …]` shape that
    /// `expand.rs` emits for `@`-referenced images.
    pub fn placeholder(&self) -> String {
        match self {
            ImageSource::Path(path) => format!("[image file: {}]", path.display()),
            ImageSource::Bytes { mime, data } => {
                format!("[image: {mime}, {} bytes]", data.len())
            }
            ImageSource::Upload { mime, name, .. } => {
                if name.trim().is_empty() {
                    format!("[image: {mime}]")
                } else {
                    format!("[image: {name}]")
                }
            }
            ImageSource::Stored {
                mime, source_path, ..
            } => match source_path {
                Some(path) => format!("[image file: {path}]"),
                None => format!("[image: {mime}]"),
            },
        }
    }
}

/// Why a message exists. Drives UI visibility and compaction rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    #[default]
    Normal,
    /// Injected between steps: task finished, agent finished, user steer.
    Injected,
    /// Summary produced by compaction; replaces older history.
    CompactionSummary,
    /// Hidden system reminder appended to a user message.
    SystemReminder,
}

/// Cache-safe mid-conversation effort change emitted immediately before the message carrying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffortUpdate {
    /// Effort active before this update (the first update in history pins the request's top-level effort).
    pub from: crate::model::Effort,
    /// New effort taking effect at this point in history.
    pub to: crate::model::Effort,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageMeta {
    pub timestamp_ms: u64,
    pub kind: MessageKind,
    /// Hidden from the transcript UI (still sent to the model).
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_estimate: Option<u32>,
    /// Actual route that produced unsigned reasoning. Older rows have no trusted origin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_route: Option<Box<crate::ModelRoute>>,
    /// Canonical workspace-relative paths fully delivered by this tool result.
    /// Old history has no coverage proof; never infer one from tool arguments.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub full_reads: Vec<String>,
    /// Files and folders the user attached to this message. The model reads them as
    /// `<attachment …/>` lines closing the message's text; the clients show them as chips.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::FileRef>,
    /// Cache-safe mid-conversation effort transition to emit on the wire immediately before this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_before: Option<EffortUpdate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
    #[serde(default)]
    pub meta: MessageMeta,
}

impl Message {
    pub fn new(role: Role, content: Vec<ContentBlock>) -> Self {
        Self {
            role,
            content,
            meta: MessageMeta {
                timestamp_ms: crate::time::now_ms(),
                ..MessageMeta::default()
            },
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::new(Role::User, vec![ContentBlock::Text { text: text.into() }])
    }

    /// User message with `text` first (when non-empty) and the images in order.
    pub fn user_with_images(text: impl Into<String>, images: &[crate::ImageRef]) -> Self {
        let text = text.into();
        let mut content = Vec::with_capacity(1 + images.len());
        if !text.is_empty() || images.is_empty() {
            content.push(ContentBlock::Text { text });
        }
        content.extend(images.iter().map(ContentBlock::image));
        Self::new(Role::User, content)
    }

    /// Tool result followed by the images it produced.
    pub fn tool_result_with_images(
        call_id: CallId,
        content: impl Into<String>,
        is_error: bool,
        images: &[crate::ImageRef],
    ) -> Self {
        let mut msg = Self::tool_result(call_id, content, is_error);
        msg.content.extend(images.iter().map(ContentBlock::image));
        msg
    }

    /// The images of this message in order.
    pub fn image_refs(&self) -> Vec<crate::ImageRef> {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Image { source } => source.image_ref(),
                ContentBlock::Text { .. }
                | ContentBlock::Reasoning { .. }
                | ContentBlock::ToolUse { .. }
                | ContentBlock::ToolResult { .. } => None,
            })
            .collect()
    }

    pub fn assistant_text(text: impl Into<String>) -> Self {
        Self::new(
            Role::Assistant,
            vec![ContentBlock::Text { text: text.into() }],
        )
    }

    pub fn tool_result(call_id: CallId, content: impl Into<String>, is_error: bool) -> Self {
        Self::new(
            Role::Tool,
            vec![ContentBlock::ToolResult {
                call_id,
                content: content.into(),
                is_error,
            }],
        )
    }

    pub fn with_kind(mut self, kind: MessageKind) -> Self {
        self.meta.kind = kind;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.meta.hidden = true;
        self
    }

    /// Concatenated text blocks (reasoning excluded).
    pub fn text(&self) -> String {
        let mut out = String::new();
        for block in &self.content {
            if let ContentBlock::Text { text } = block {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
        out
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&CallId, &str, &Value)> {
        self.content.iter().filter_map(|block| match block {
            ContentBlock::ToolUse { id, name, input } => Some((id, name.as_str(), input)),
            ContentBlock::Text { .. }
            | ContentBlock::Reasoning { .. }
            | ContentBlock::ToolResult { .. }
            | ContentBlock::Image { .. } => None,
        })
    }

    /// Whether any block is an image.
    pub fn has_images(&self) -> bool {
        self.content
            .iter()
            .any(|b| matches!(b, ContentBlock::Image { .. }))
    }

    pub fn has_tool_uses(&self) -> bool {
        self.tool_uses().next().is_some()
    }

    /// Characters that will be sent to the model.
    pub fn char_len(&self) -> usize {
        self.content
            .iter()
            .map(|block| match block {
                ContentBlock::Text { text } => text.chars().count(),
                ContentBlock::Reasoning { text, .. } => text.chars().count(),
                ContentBlock::ToolUse { name, input, .. } => name.len() + input.to_string().len(),
                ContentBlock::ToolResult { content, .. } => content.chars().count(),
                ContentBlock::Image { source } => source.estimate_chars(),
            })
            .sum()
    }

    /// chars/4 heuristic, the same everywhere in Pled Harness.
    pub fn estimate_tokens(&self) -> u32 {
        estimate_tokens_for_chars(self.char_len())
    }
}

/// Tool definition advertised to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl ToolDefinition {
    pub fn estimate_tokens(&self) -> u32 {
        let chars = self.name.len() + self.description.len() + self.input_schema.to_string().len();
        estimate_tokens_for_chars(chars)
    }
}

/// The chars/4 token heuristic used for budgets when the provider has not
/// reported real usage yet.
pub fn estimate_tokens(text: &str) -> u32 {
    estimate_tokens_for_chars(text.chars().count())
}

pub fn estimate_tokens_for_chars(chars: usize) -> u32 {
    chars.div_ceil(4) as u32
}

/// Size limit for a tool call's transcript preview, shown and expanded by the client.
/// Display-only: the model-facing `content` has its own cap.
pub const PREVIEW_CAP_CHARS: usize = 16_000;

/// Smallest cap that leaves room for the marker line. Below it the head+tail cut
/// runs without one: the marker would not fit, and a marker that eats a quarter
/// of the budget is worse than a silent cut at that size.
const TRUNCATION_MARKER_MIN_CAP: usize = 64;

/// The marker line [`truncate_head_tail`] puts between head and tail (empty when
/// `cap` is too small for it). For callers that cut head and tail without
/// holding the whole text in memory.
pub fn truncation_marker(dropped: usize, cap: usize) -> String {
    if cap >= TRUNCATION_MARKER_MIN_CAP {
        format!("\n\n[... {dropped} characters truncated ...]\n\n")
    } else {
        String::new()
    }
}

/// Cut `text` to `cap` characters of payload, keeping head and tail.
///
/// The result is `cap` characters of useful text **plus** the marker line
/// (`"... N characters truncated ..."`), so a caller budgeting on the result has
/// to allow `cap + marker` — the marker is never subtracted from the payload,
/// because callers cap the *payload* they asked for and the marker is
/// information about what was lost on top of it.
///
/// * `cap == 0` → empty string, no marker, nothing kept.
/// * `0 < cap < 64` → head/tail split 2/3 – 1/3, **no marker** (it does not fit).
/// * `cap >= 64` and `text` longer than `cap` → head/tail split 2/3 – 1/3 with the
///   marker naming how many characters were dropped.
///
/// Splits happen on character boundaries, so multi-byte UTF-8 is never cut in the
/// middle. Used for tool outputs and injections.
pub fn truncate_head_tail(text: &str, cap: usize) -> String {
    truncate_head_tail_with(text, cap, |_, _| {})
}

/// Report the exact removed byte span and replacement length to consumers
/// carrying offsets into the original (including cuts without a marker).
pub fn truncate_head_tail_with(
    text: &str,
    cap: usize,
    cut: impl FnOnce(std::ops::Range<usize>, usize),
) -> String {
    if cap == 0 {
        cut(0..text.len(), 0);
        return String::new();
    }
    let total = text.chars().count();
    if total <= cap {
        return text.to_string();
    }
    let head_len = cap * 2 / 3;
    let tail_len = cap - head_len;
    let head_end = text
        .char_indices()
        .nth(head_len)
        .map_or(text.len(), |(i, _)| i);
    let tail_start = text
        .char_indices()
        .rev()
        .nth(tail_len - 1)
        .map_or(0, |(i, _)| i);
    let mut out = String::with_capacity(head_end + text.len() - tail_start + 48);
    out.push_str(&text[..head_end]);
    out.push_str(&truncation_marker(total - cap, cap));
    cut(head_end..tail_start, out.len() - head_end);
    out.push_str(&text[tail_start..]);
    out
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod message_tests;
