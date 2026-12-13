//! ACP prompt content blocks as the text, images and attachments of a Pled Harness
//! user message.

use agent_client_protocol::v1::schema::{ContentBlock, EmbeddedResourceResource};
use base64::Engine;
use pled_harness_types::Attachment;
use pled_harness_types::message::ImageSource;

/// Image blocks of an ACP prompt as daemon attachments, in order. The daemon
/// prepares (downscales, re-encodes) and stores them.
pub fn prompt_content_to_attachments(prompt: &[ContentBlock]) -> Vec<Attachment> {
    prompt
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Image(img) => Some(Attachment {
                mime: img.mime_type.clone(),
                data: img.data.clone(),
                name: None,
            }),
            _ => None,
        })
        .collect()
}

/// Extracts plain prompt text from ACP prompt content blocks (images are left
/// out; see [`prompt_content_to_parts`]).
pub fn prompt_content_to_text(prompt: &[ContentBlock]) -> String {
    prompt_content_to_parts(prompt).0
}

/// Base64 length cap for one image block, matching the TUI's 20 MiB paste
/// limit (`IMAGE_PASTE_MAX_BYTES`) after decoding — 4/3 ratio plus padding.
/// Checked before decoding so an oversized payload never allocates the
/// decoded buffer.
pub(crate) const MAX_IMAGE_B64_LEN: usize = 20 * 1024 * 1024 * 4 / 3 + 8;

/// Extracts prompt text and attached images from ACP prompt content blocks.
///
/// Text blocks, embedded text resources and resource links fold into one
/// string; `Image` blocks decode into `ImageSource::Bytes`. An image that
/// fails base64 decoding or exceeds the size cap degrades to a text
/// placeholder rather than failing the whole prompt.
pub fn prompt_content_to_parts(prompt: &[ContentBlock]) -> (String, Vec<ImageSource>) {
    let mut text_parts = Vec::new();
    let mut images = Vec::new();
    for block in prompt {
        match block {
            ContentBlock::Text(t) => {
                text_parts.push(t.text.clone());
            }
            ContentBlock::Image(img) => {
                let mime = &img.mime_type;
                if img.data.len() > MAX_IMAGE_B64_LEN {
                    text_parts.push(format!("[image: {mime}, too large]"));
                } else {
                    match base64::engine::general_purpose::STANDARD.decode(&img.data) {
                        Ok(data) => images.push(ImageSource::Bytes {
                            mime: mime.clone(),
                            data,
                        }),
                        Err(_) => text_parts.push(format!("[image: {mime}, undecodable]")),
                    }
                }
            }
            ContentBlock::Audio(_) => {}
            ContentBlock::Resource(r) => match &r.resource {
                EmbeddedResourceResource::TextResourceContents(t) => {
                    let uri = &t.uri;
                    let text = &t.text;
                    text_parts.push(format!("\n--- Resource: {uri} ---\n{text}\n"));
                }
                EmbeddedResourceResource::BlobResourceContents(b) => {
                    let uri = &b.uri;
                    text_parts.push(format!("\n--- Binary Resource: {uri} ---\n"));
                }
                _ => {}
            },
            ContentBlock::ResourceLink(l) => {
                let uri = &l.uri;
                text_parts.push(format!(" {uri}"));
            }
            _ => {}
        }
    }
    (text_parts.join(""), images)
}
