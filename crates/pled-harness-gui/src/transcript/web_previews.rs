//! [`WebPreviews`]: screenshots of web pages and HTML files, taken when the user asks
//! (`Preview`), never on their own.
//!
//! * Shooting: `files::preview::capture` on the background executor (a headless browser, at
//!   most `preview::TIMEOUT`); the PNG is decoded to a texture of at most [`PREVIEW_EDGE`] on
//!   the long side and dropped, nothing is written to disk past the shot itself.
//! * Owner: `TranscriptView`, one entity. Cap: [`MAX_PREVIEWS`] textures, least recently drawn
//!   first, released from the GPU atlas when dropped. Cleared with the transcript (session
//!   switch, reset).

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, SharedString};
use pled_harness_i18n::t;

use super::thumbs::{Lru, decode_full};
use crate::files::preview::capture;

/// Previews kept.
pub const MAX_PREVIEWS: usize = 4;
/// Long side of a preview texture.
pub const PREVIEW_EDGE: u32 = 960;
const MAX_BYTES: usize = MAX_PREVIEWS * (PREVIEW_EDGE as usize * 600 * 4);

#[derive(Clone)]
pub enum PreviewState {
    Shooting,
    Ready(Arc<RenderImage>),
    Failed(SharedString),
}

pub struct WebPreviews {
    done: Lru<PreviewState>,
    /// URLs being shot right now; one browser per URL at a time.
    shooting: HashSet<String>,
}

impl Default for WebPreviews {
    fn default() -> Self {
        Self {
            done: Lru::new(MAX_PREVIEWS, MAX_BYTES),
            shooting: HashSet::new(),
        }
    }
}

impl WebPreviews {
    /// Where the preview of `url` stands; `None` before anyone asked.
    pub fn state(&mut self, url: &str) -> Option<PreviewState> {
        if self.shooting.contains(url) {
            return Some(PreviewState::Shooting);
        }
        self.done.get(url).cloned()
    }

    /// Takes a (new) screenshot of `url`; a shot already running is left alone.
    pub fn shoot(&mut self, url: String, cx: &mut Context<Self>) {
        if !self.shooting.insert(url.clone()) {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let shot_url = url.clone();
            let result = cx
                .background_spawn(async move {
                    let png = capture(&shot_url).map_err(|error| error.to_string())?;
                    decode_full(&png, PREVIEW_EDGE)
                        .and_then(|decoded| decoded.into_render_image())
                        .ok_or_else(|| t!("transcript-preview-decode-failed"))
                })
                .await;
            let _ = this.update(cx, |this, cx| this.finish(url, result, cx));
        })
        .detach();
    }

    fn finish(
        &mut self,
        url: String,
        result: Result<Arc<RenderImage>, String>,
        cx: &mut Context<Self>,
    ) {
        // A `clear` in between forgot this shot.
        if !self.shooting.remove(&url) {
            if let Ok(image) = result {
                cx.drop_image(image, None);
            }
            return;
        }
        let (state, bytes) = match result {
            Ok(image) => {
                let bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
                (PreviewState::Ready(image), bytes)
            }
            Err(message) => (PreviewState::Failed(message.into()), 0),
        };
        let dropped = self.done.insert(url, state, bytes);
        release(dropped, cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.shooting.clear();
        let dropped = self.done.drain();
        release(dropped, cx);
    }
}

fn release(states: Vec<PreviewState>, cx: &mut Context<WebPreviews>) {
    for state in states {
        match state {
            PreviewState::Ready(image) => cx.drop_image(image, None),
            PreviewState::Shooting | PreviewState::Failed(_) => {}
        }
    }
}
