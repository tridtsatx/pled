//! The terminal's side of inline images (spec §6): the detected protocol, the
//! cell size in pixels, the payloads encoded for the terminal and what it shows.
//!
//! * Owner: one per process (`AppState.graphics`) — there is one terminal.
//! * Payloads: encoded off the frame path ([`encode`], on `spawn_blocking`),
//!   keyed by image + protocol + visible rows + cell size (+ the kitty id), so
//!   a scroll that changes the crop asks for a new one and a stale one is never
//!   drawn. At most [`MAX_PAYLOADS`] / [`MAX_PAYLOAD_BYTES`], least recently
//!   used first; a failure is kept so it is not retried every frame.
//! * Boxes: the decoded image scaled to its cell box, so a new crop costs a
//!   crop and an encode, not a decode. At most [`MAX_BOXES`] / [`MAX_BOX_BYTES`].
//! * Jobs: at most [`MAX_IN_FLIGHT`] encodes running, [`MAX_WANTS`] waiting.
//! * Screen: the sixel / iTerm2 placements the last frame drew and the kitty
//!   images the terminal holds (the live cap, or what one frame draws if more).
//!   The frame's image pass (`ui::graphics`) diffs against them and plans what
//!   the app loop writes after the frame, inside its synchronized update.
//! * No timers: a finished job marks the state dirty, nothing polls.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use pled_harness_image::{BoxImage, CellPx, GraphicsProtocol};
use ratatui::buffer::Cell;
use ratatui::layout::Rect;

use super::image_cache::ImageKey;
use super::lru::Lru;

#[cfg(test)]
#[path = "graphics_tests.rs"]
mod graphics_tests;

pub const MAX_PAYLOADS: usize = 24;
pub const MAX_PAYLOAD_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_BOXES: usize = 4;
pub const MAX_BOX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_IN_FLIGHT: usize = 2;
pub const MAX_WANTS: usize = 16;

/// One encoded payload: an image's visible rows for one protocol.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PayloadKey {
    pub image: ImageKey,
    pub proto: GraphicsProtocol,
    /// Visible cell rows `start..end` (kitty: all of them).
    pub rows: (u16, u16),
    pub cell: CellPx,
    /// The kitty image id the transmit carries; 0 for the other protocols.
    pub id: u32,
}

impl PayloadKey {
    fn box_key(&self) -> (ImageKey, CellPx) {
        (self.image.clone(), self.cell)
    }
}

/// What the cache answers for a payload.
#[derive(Clone, Debug)]
pub enum Payload {
    Ready(Arc<String>),
    /// Not encoded yet: a want was recorded.
    Pending,
    /// The encode failed; the caller falls back to half blocks.
    Failed,
}

/// An encode for a blocking thread, with the scaled box when it is cached.
#[derive(Clone, Debug)]
pub struct EncodeJob {
    pub key: PayloadKey,
    pub boxed: Option<Arc<BoxImage>>,
}

/// An encode's result: the box it was cut from (kept for the next crop) and
/// the payload.
pub type EncodeResult = Result<(Arc<BoxImage>, Arc<String>), String>;

/// A sixel or iTerm2 image drawn at `area`, showing cell rows `rows`.
/// `fingerprint` hashes the cells under it: when ratatui rewrites any of them
/// the image is drawn again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub id: u32,
    pub area: Rect,
    pub rows: (u16, u16),
    pub proto: GraphicsProtocol,
    pub fingerprint: u64,
}

/// What the app loop writes after a frame, in order: the cells of vacated
/// placements (so no ghost pixels stay), the positioned payloads, the kitty
/// transmits and deletes.
#[derive(Debug, Default)]
pub struct Plan {
    pub repaint: Vec<(u16, u16, Cell)>,
    pub draws: Vec<(u16, u16, Arc<String>)>,
    pub kitty: Vec<String>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.repaint.is_empty() && self.draws.is_empty() && self.kitty.is_empty()
    }
}

#[derive(Debug)]
pub struct Graphics {
    /// Detected once at start from the environment; `[ui] images` overrides it.
    pub detected: GraphicsProtocol,
    /// Pixel size of a cell, read at start and on every resize.
    pub cell: CellPx,
    /// Inside tmux / screen / zellij: kitty and iTerm2 escapes do not pass.
    pub multiplexer: bool,
    /// The one notice that an asked-for protocol is drawn as half blocks.
    pub(crate) downgrade_noted: bool,
    payloads: Lru<PayloadKey, Result<Arc<String>, String>>,
    boxes: Lru<(ImageKey, CellPx), Arc<BoxImage>>,
    in_flight: HashSet<PayloadKey>,
    wants: Vec<PayloadKey>,
    /// Crops encoded ahead when the pool has room after `wants`.
    prefetch: Vec<PayloadKey>,
    pub(crate) on_screen: Vec<Placement>,
    /// Kitty images the terminal holds, least recently drawn first.
    pub(crate) kitty: VecDeque<(u32, ImageKey)>,
    pub(crate) plan: Plan,
    /// The frame area the last pass saw: a resize repaints the whole screen.
    pub(crate) last_area: Rect,
}

impl Graphics {
    pub fn new(detected: GraphicsProtocol, cell: CellPx) -> Self {
        Self {
            detected,
            cell,
            multiplexer: false,
            downgrade_noted: false,
            payloads: Lru::new(MAX_PAYLOADS, MAX_PAYLOAD_BYTES),
            boxes: Lru::new(MAX_BOXES, MAX_BOX_BYTES),
            in_flight: HashSet::new(),
            wants: Vec::new(),
            prefetch: Vec::new(),
            on_screen: Vec::new(),
            kitty: VecDeque::new(),
            plan: Plan::default(),
            last_area: Rect::default(),
        }
    }

    /// The payload for `key`; a miss records a want and nothing is encoded here.
    pub fn payload(&mut self, key: &PayloadKey) -> Payload {
        match self.payloads.get(key) {
            Some(Ok(payload)) => Payload::Ready(Arc::clone(payload)),
            Some(Err(_)) => Payload::Failed,
            None => {
                if !self.in_flight.contains(key)
                    && !self.wants.contains(key)
                    && self.wants.len() < MAX_WANTS
                {
                    self.wants.push(key.clone());
                }
                Payload::Pending
            }
        }
    }

    /// Encode `key` ahead of need, after this frame's real wants and only
    /// while the pool has room: the crop an image cut by a viewport edge shows
    /// once one more line scrolls, so streaming text does not flash half
    /// blocks over it on every line.
    pub fn prefetch(&mut self, key: PayloadKey) {
        if !self.payloads.contains(&key)
            && !self.in_flight.contains(&key)
            && !self.wants.contains(&key)
            && !self.prefetch.contains(&key)
            && self.prefetch.len() < MAX_WANTS
        {
            self.prefetch.push(key);
        }
    }

    /// Drop the encodes asked for and not started (a new frame asks anew).
    pub fn clear_wants(&mut self) {
        self.wants.clear();
        self.prefetch.clear();
    }

    /// A kitty payload went out: the terminal holds the pixels now, so the
    /// copy here is only weight.
    pub fn forget_payload(&mut self, key: &PayloadKey) {
        self.payloads.remove(key);
    }

    /// The encodes to start now, claimed: at most [`MAX_IN_FLIGHT`] running,
    /// what the frame shows first, prefetches with what room is left.
    pub fn take_jobs(&mut self) -> Vec<EncodeJob> {
        let mut jobs = Vec::new();
        let wants = std::mem::take(&mut self.wants);
        self.wants = self.claim(wants, &mut jobs);
        let prefetch = std::mem::take(&mut self.prefetch);
        self.prefetch = self.claim(prefetch, &mut jobs);
        jobs
    }

    /// Start what the pool has room for; hand back what has to wait.
    fn claim(&mut self, keys: Vec<PayloadKey>, jobs: &mut Vec<EncodeJob>) -> Vec<PayloadKey> {
        let mut waiting = Vec::new();
        for key in keys {
            if self.payloads.contains(&key) || self.in_flight.contains(&key) {
                continue;
            }
            if self.in_flight.len() >= MAX_IN_FLIGHT {
                waiting.push(key);
                continue;
            }
            let boxed = self.boxes.get(&key.box_key()).cloned();
            self.in_flight.insert(key.clone());
            jobs.push(EncodeJob { key, boxed });
        }
        waiting
    }

    /// An encode finished: keep the payload (or the failure) and the box.
    pub fn finish(&mut self, key: PayloadKey, result: EncodeResult) {
        self.in_flight.remove(&key);
        match result {
            Ok((boxed, payload)) => {
                let box_bytes = boxed.approx_bytes();
                self.boxes.insert(key.box_key(), boxed, box_bytes);
                let bytes = payload.len();
                self.payloads.insert(key, Ok(payload), bytes);
            }
            Err(err) => {
                log::debug!("inline image payload not encoded: {err}");
                self.payloads.insert(key, Err(err), 0);
            }
        }
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// The cell size changed (resize, font zoom): payloads of the old size are
    /// unreachable by key; drop them now instead of letting them age out.
    pub fn set_cell(&mut self, cell: CellPx) {
        if cell != self.cell {
            self.cell = cell;
            self.payloads.clear();
            self.boxes.clear();
        }
    }

    /// The terminal lost what it showed (the TUI was suspended for a child
    /// process, whose teardown deletes every kitty image): draw everything again.
    pub fn screen_lost(&mut self) {
        self.on_screen.clear();
        self.kitty.clear();
    }

    pub fn take_plan(&mut self) -> Plan {
        std::mem::take(&mut self.plan)
    }

    /// Whether the terminal holds `id` with these pixels; marks it drawn.
    pub(crate) fn kitty_holds(&mut self, id: u32, key: &ImageKey) -> bool {
        let Some(pos) = self.kitty.iter().position(|(held, _)| *held == id) else {
            return false;
        };
        if self.kitty[pos].1 != *key {
            // An id reused for other pixels (the counter wrapped): send again.
            self.kitty.remove(pos);
            return false;
        }
        if let Some(entry) = self.kitty.remove(pos) {
            self.kitty.push_back(entry);
        }
        true
    }

    pub(crate) fn kitty_add(&mut self, id: u32, key: ImageKey) {
        self.kitty.retain(|(held, _)| *held != id);
        self.kitty.push_back((id, key));
    }

    /// Delete the least recently drawn kitty images past `keep`, never one in
    /// `drawn` (this frame shows it); the deletes go into the plan.
    pub(crate) fn kitty_trim(&mut self, keep: usize, drawn: &HashSet<u32>) {
        let mut i = 0;
        while self.kitty.len() > keep && i < self.kitty.len() {
            if drawn.contains(&self.kitty[i].0) {
                i += 1;
                continue;
            }
            if let Some((id, _)) = self.kitty.remove(i) {
                self.plan.kitty.push(pled_harness_image::kitty::delete(id));
            }
        }
    }

    /// Delete every kitty image (the protocol is no longer kitty).
    pub(crate) fn kitty_drop_all(&mut self) {
        for (id, _) in self.kitty.drain(..) {
            self.plan.kitty.push(pled_harness_image::kitty::delete(id));
        }
    }
}

/// Encode one payload: decode and scale the image unless its box came along,
/// then cut and encode the visible rows. Blocking: file IO, decoding,
/// quantization — `spawn_blocking` only.
pub fn encode(job: &EncodeJob) -> EncodeResult {
    let key = &job.key;
    let boxed = match &job.boxed {
        Some(boxed) => Arc::clone(boxed),
        None => {
            let bytes = super::image_cache::load(&key.image.src)?;
            Arc::new(
                BoxImage::decode(&bytes, key.image.cols, key.image.rows, key.cell)
                    .map_err(|e| e.to_string())?,
            )
        }
    };
    let payload =
        pled_harness_image::graphic::encode(key.proto, &boxed, key.rows.0..key.rows.1, key.id)
            .map_err(|e| e.to_string())?;
    Ok((boxed, Arc::new(payload)))
}
