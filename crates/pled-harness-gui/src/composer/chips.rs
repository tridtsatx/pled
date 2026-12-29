//! Pure attachment chip list operations, queued steer list, and lightweight
//! image header MIME/dimension parsing (no full image decode on the UI thread).

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pled_harness_i18n::t;

use crate::files::attach_chip::{kind_of_path, meta_label};

use pled_harness_types::{MAX_UPLOAD_BYTES, MAX_UPLOAD_MESSAGE_BYTES};

use super::types::{AttachRejection, ComposerFile, ComposerImage};

/// Maximum simultaneous attachment chips held in the composer.
pub const MAX_ATTACHMENTS: usize = 16;

/// Maximum raw file size accepted for an image attachment (16 MiB, matching daemon preparation).
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum queued steering chips retained while a turn runs.
pub const MAX_QUEUED_STEERS: usize = 16;

/// Line-count threshold at or above which plain clipboard pastes auto-wrap into a file chip.
pub const PASTE_WRAP_MIN_LINES: usize = 10;

/// Character-count threshold at or above which plain clipboard pastes auto-wrap into a file chip.
pub const PASTE_WRAP_MIN_CHARS: usize = 1_500;

/// Kind of removable attachment chip in the composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentKind {
    Image(ComposerImage),
    File {
        path: PathBuf,
        name: String,
        size_bytes: Option<u64>,
        is_dir: bool,
    },
    /// A file that is already on the remote host (a queued message taken back into the draft):
    /// it goes out as the upload it is, not from a path on this computer.
    Uploaded {
        name: String,
        hash: String,
        size_bytes: Option<u64>,
    },
    /// Large clipboard text auto-wrapped into an editable virtual UTF-8 file chip.
    PastedText {
        name: String,
        text: String,
        line_count: usize,
        byte_count: usize,
    },
}

/// Pure metadata for one removable attachment chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentChip {
    pub id: u64,
    pub kind: AttachmentKind,
    pub dimensions: Option<(u32, u32)>,
    pub display_name: String,
    pub meta_label: String,
}

impl AttachmentChip {
    pub fn as_image(&self) -> Option<&ComposerImage> {
        match &self.kind {
            AttachmentKind::Image(img) => Some(img),
            AttachmentKind::File { .. }
            | AttachmentKind::Uploaded { .. }
            | AttachmentKind::PastedText { .. } => None,
        }
    }

    pub fn as_pasted_text(&self) -> Option<(&str, &str)> {
        match &self.kind {
            AttachmentKind::PastedText { name, text, .. } => Some((name.as_str(), text.as_str())),
            AttachmentKind::Image(_)
            | AttachmentKind::File { .. }
            | AttachmentKind::Uploaded { .. } => None,
        }
    }
}

/// Why a window that drives a remote host cannot send `chip`, if it cannot: a file reaches the
/// host as an upload (at most [`MAX_UPLOAD_BYTES`], and at most [`MAX_UPLOAD_MESSAGE_BYTES`]
/// for the whole message: `message_bytes` is what the draft's file chips weigh together,
/// `chip` included), and a folder has no such form. Images travel as images, an uploaded file
/// is on the host already.
pub fn remote_rejection(chip: &AttachmentChip, message_bytes: u64) -> Option<AttachRejection> {
    let (name, size_bytes, is_dir) = match &chip.kind {
        AttachmentKind::File {
            name,
            size_bytes,
            is_dir,
            ..
        } => (name, *size_bytes, *is_dir),
        AttachmentKind::PastedText {
            name, byte_count, ..
        } => (name, Some(*byte_count as u64), false),
        AttachmentKind::Image(_) | AttachmentKind::Uploaded { .. } => return None,
    };
    let name = name.clone();
    if is_dir {
        Some(AttachRejection::Folder { name })
    } else if size_bytes.is_none() {
        Some(AttachRejection::Unreadable { name })
    } else if size_bytes.is_some_and(|size| size > MAX_UPLOAD_BYTES) {
        Some(AttachRejection::TooLarge { name })
    } else if message_bytes > MAX_UPLOAD_MESSAGE_BYTES {
        Some(AttachRejection::TotalTooLarge { name })
    } else {
        None
    }
}

/// Capped list of removable attachment chips (images and dropped non-image files).
#[derive(Clone, Debug, Default)]
pub struct AttachmentList {
    chips: Vec<AttachmentChip>,
    next_id: u64,
    image_seq: usize,
    paste_seq: usize,
}

impl AttachmentList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.chips.is_empty()
    }

    /// Bytes the files of the message put on a remote host: what its file chips weigh (a
    /// folder cannot be sent, an image travels as an image).
    pub fn upload_bytes(&self) -> u64 {
        self.chips
            .iter()
            .map(|chip| match &chip.kind {
                AttachmentKind::File {
                    size_bytes,
                    is_dir: false,
                    ..
                }
                | AttachmentKind::Uploaded { size_bytes, .. } => size_bytes.unwrap_or(0),
                AttachmentKind::PastedText { byte_count, .. } => *byte_count as u64,
                AttachmentKind::File { is_dir: true, .. } | AttachmentKind::Image(_) => 0,
            })
            .sum()
    }

    pub fn len(&self) -> usize {
        self.chips.len()
    }

    pub fn items(&self) -> &[AttachmentChip] {
        &self.chips
    }

    pub fn get(&self, id: u64) -> Option<&AttachmentChip> {
        self.chips.iter().find(|chip| chip.id == id)
    }

    /// Appends an image chip if below [`MAX_ATTACHMENTS`] and [`MAX_IMAGE_BYTES`].
    /// Returns the created chip's unique id, or `None` if capped/empty.
    pub fn push_image(&mut self, mut image: ComposerImage) -> Option<u64> {
        if self.chips.len() >= MAX_ATTACHMENTS
            || (image.bytes.is_empty() && image.uploaded.is_none())
            || image.bytes.len() > MAX_IMAGE_BYTES
        {
            return None;
        }
        self.image_seq += 1;
        let display_name = image
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                let seq = self.image_seq;
                let fallback = t!("composer-attach-image-name", index = seq);
                image.name = Some(fallback.clone());
                fallback
            });
        let dimensions = parse_image_dimensions(&image.bytes);
        let meta_label = if image.bytes.is_empty() && image.uploaded.is_some() {
            image
                .mime
                .strip_prefix("image/")
                .unwrap_or(&image.mime)
                .to_owned()
        } else {
            format_image_meta(dimensions, &image.mime, image.bytes.len())
        };
        let id = self.alloc_id();
        self.chips.push(AttachmentChip {
            id,
            kind: AttachmentKind::Image(image),
            dimensions,
            display_name,
            meta_label,
        });
        Some(id)
    }

    /// Appends a dropped non-image file chip if below [`MAX_ATTACHMENTS`].
    pub fn push_file(
        &mut self,
        path: PathBuf,
        size_bytes: Option<u64>,
        is_dir: bool,
    ) -> Option<u64> {
        if self.chips.len() >= MAX_ATTACHMENTS {
            return None;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map_or_else(|| path.display().to_string(), ToOwned::to_owned);
        let meta_label = meta_label(size_bytes, kind_of_path(&path, is_dir));
        let id = self.alloc_id();
        self.chips.push(AttachmentChip {
            id,
            display_name: name.clone(),
            kind: AttachmentKind::File {
                path,
                name,
                size_bytes,
                is_dir,
            },
            dimensions: None,
            meta_label,
        });
        Some(id)
    }

    /// Appends a chip for a file the remote host already holds under `hash`.
    pub fn push_uploaded(
        &mut self,
        name: String,
        hash: String,
        size_bytes: Option<u64>,
    ) -> Option<u64> {
        if self.chips.len() >= MAX_ATTACHMENTS {
            return None;
        }
        let kind = kind_of_path(Path::new(&name), false);
        let meta_label = meta_label(size_bytes, kind);
        let id = self.alloc_id();
        self.chips.push(AttachmentChip {
            id,
            display_name: name.clone(),
            kind: AttachmentKind::Uploaded {
                name,
                hash,
                size_bytes,
            },
            dimensions: None,
            meta_label,
        });
        Some(id)
    }

    /// Appends an auto-wrapped pasted-text chip (`paste-N.txt`) if below
    /// [`MAX_ATTACHMENTS`] and [`MAX_UPLOAD_BYTES`].
    pub fn push_pasted_text(&mut self, raw_text: String) -> Option<u64> {
        let text = normalize_pasted_text(&raw_text);
        if self.chips.len() >= MAX_ATTACHMENTS
            || text.is_empty()
            || text.len() as u64 > MAX_UPLOAD_BYTES
        {
            return None;
        }
        self.paste_seq += 1;
        let name = format!("paste-{}.txt", self.paste_seq);
        let line_count = count_text_lines(&text);
        let byte_count = text.len();
        let meta_label = format_pasted_meta(line_count, byte_count);
        let id = self.alloc_id();
        self.chips.push(AttachmentChip {
            id,
            display_name: name.clone(),
            kind: AttachmentKind::PastedText {
                name,
                text,
                line_count,
                byte_count,
            },
            dimensions: None,
            meta_label,
        });
        Some(id)
    }

    /// Replaces the text of a [`AttachmentKind::PastedText`] chip and refreshes its metadata.
    pub fn update_pasted_text(&mut self, id: u64, raw_text: String) -> bool {
        let text = normalize_pasted_text(&raw_text);
        if text.len() as u64 > MAX_UPLOAD_BYTES {
            return false;
        }
        let Some(chip) = self.chips.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        let AttachmentKind::PastedText {
            text: slot,
            line_count,
            byte_count,
            ..
        } = &mut chip.kind
        else {
            return false;
        };
        *line_count = count_text_lines(&text);
        *byte_count = text.len();
        *slot = text;
        chip.meta_label = format_pasted_meta(*line_count, *byte_count);
        true
    }

    /// Removes a [`AttachmentKind::PastedText`] chip and returns its UTF-8 text.
    pub fn take_pasted_text(&mut self, id: u64) -> Option<String> {
        let pos = self
            .chips
            .iter()
            .position(|c| c.id == id && matches!(c.kind, AttachmentKind::PastedText { .. }))?;
        match self.chips.remove(pos).kind {
            AttachmentKind::PastedText { text, .. } => Some(text),
            AttachmentKind::Image(_)
            | AttachmentKind::File { .. }
            | AttachmentKind::Uploaded { .. } => None,
        }
    }

    /// Appends `path` as a chip: a folder or file chip, or an image chip for an image (read
    /// whole, up to [`MAX_IMAGE_BYTES`]). The new chip's id; `None` when the list is full.
    pub fn push_path(&mut self, path: &Path) -> Option<u64> {
        let meta = fs::metadata(path).ok();
        let is_dir = meta.as_ref().is_some_and(fs::Metadata::is_dir);
        let size_bytes = meta.as_ref().map(fs::Metadata::len);
        if is_dir {
            return self.push_file(path.to_path_buf(), None, true);
        }

        let within_image_cap = size_bytes.is_none_or(|len| len <= MAX_IMAGE_BYTES as u64);
        let looks_image =
            within_image_cap && (is_image_extension(path) || sniff_header_is_image(path));
        if looks_image
            && let Ok(bytes) = fs::read(path)
            && let Some(mime) = detect_image_mime(&bytes, Some(path))
        {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned);
            return self.push_image(ComposerImage {
                bytes: Arc::from(bytes),
                mime: mime.to_owned(),
                name,
                path: Some(path.to_path_buf()),
                uploaded: None,
            });
        }
        self.push_file(path.to_path_buf(), size_bytes, false)
    }

    /// Removes the chip with `id`, returning it if found.
    pub fn remove_by_id(&mut self, id: u64) -> Option<AttachmentChip> {
        let pos = self.chips.iter().position(|c| c.id == id)?;
        Some(self.chips.remove(pos))
    }

    /// Pops the last attachment chip (e.g. Backspace on an empty input).
    pub fn pop_last(&mut self) -> Option<AttachmentChip> {
        self.chips.pop()
    }

    /// Drains all chips, returning them for resource cleanup.
    pub fn drain_all(&mut self) -> Vec<AttachmentChip> {
        std::mem::take(&mut self.chips)
    }

    /// Composes the final `(text, images, files)` payload for `ComposerEvent::Submit`
    /// without mutating `self`. File chips stay out of the text: the message attaches them,
    /// and the agent gets a reference to each, not a path to guess at.
    pub fn compose_submit_payload(
        &self,
        raw_text: &str,
    ) -> (String, Vec<ComposerImage>, Vec<ComposerFile>) {
        let mut images = Vec::new();
        let mut files = Vec::new();
        for chip in &self.chips {
            match &chip.kind {
                AttachmentKind::Image(img) => images.push(img.clone()),
                AttachmentKind::File {
                    path,
                    name,
                    size_bytes,
                    is_dir,
                } => files.push(ComposerFile {
                    path: Some(path.clone()),
                    name: name.clone(),
                    size_bytes: *size_bytes,
                    is_dir: *is_dir,
                    uploaded: None,
                    inline_bytes: None,
                }),
                AttachmentKind::Uploaded {
                    name,
                    hash,
                    size_bytes,
                } => files.push(ComposerFile {
                    path: None,
                    name: name.clone(),
                    size_bytes: *size_bytes,
                    is_dir: false,
                    uploaded: Some(hash.clone()),
                    inline_bytes: None,
                }),
                AttachmentKind::PastedText {
                    name,
                    text,
                    byte_count,
                    ..
                } => files.push(ComposerFile {
                    path: None,
                    name: name.clone(),
                    size_bytes: Some(*byte_count as u64),
                    is_dir: false,
                    uploaded: None,
                    inline_bytes: Some(Arc::from(text.as_bytes())),
                }),
            }
        }
        (raw_text.trim().to_owned(), images, files)
    }

    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// Capped list of queued steering preview chips displayed while a turn runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueuedSteerList {
    items: Vec<String>,
}

impl QueuedSteerList {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// Pushes a steer chip label, evicting the oldest if [`MAX_QUEUED_STEERS`] is exceeded.
    pub fn push(&mut self, text: impl Into<String>) {
        let normalized = text.into().split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return;
        }
        if self.items.len() >= MAX_QUEUED_STEERS {
            self.items.remove(0);
        }
        self.items.push(normalized);
    }

    /// Replaces the entire list (capped to [`MAX_QUEUED_STEERS`]).
    pub fn set_all(&mut self, items: impl IntoIterator<Item = String>) {
        self.items.clear();
        for item in items.into_iter().take(MAX_QUEUED_STEERS) {
            self.push(item);
        }
    }

    /// Removes and returns the newest chip (Up-arrow recall of a queued message).
    pub fn pop_last(&mut self) -> Option<String> {
        self.items.pop()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

fn sniff_header_is_image(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 32];
    let Ok(n) = file.read(&mut buf) else {
        return false;
    };
    detect_image_mime(&buf[..n], None).is_some()
}

/// Detects an image MIME type from magic bytes first, then by file extension.
pub fn detect_image_mime(bytes: &[u8], path: Option<&Path>) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        return Some("image/bmp");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/ico");
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return Some("image/tiff");
    }

    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        "ico" => Some("image/ico"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}

/// Checks whether a file path has a recognized image extension.
pub fn is_image_extension(path: &Path) -> bool {
    detect_image_mime(&[], Some(path)).is_some()
}

/// Parses `(width, height)` from PNG, GIF, BMP, JPEG, or WebP headers without full decoding.
pub fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG IHDR: 8-byte signature + 4-byte length + "IHDR" + u32 width + u32 height.
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF logical screen descriptor.
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return (w > 0 && h > 0).then_some((w, h));
    }
    // BMP DIB header.
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG SOF0/SOF1/SOF2 marker scan.
    if bytes.len() >= 4 && bytes.starts_with(&[0xFF, 0xD8]) {
        return parse_jpeg_dimensions(bytes);
    }
    // WebP VP8 / VP8L / VP8X.
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return parse_webp_dimensions(bytes);
    }
    None
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let marker = bytes[i];
        i += 1;
        if matches!(marker, 0xD8 | 0xD9 | 0x01) || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            return None;
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            return None;
        }
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 7 {
            let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            return (w > 0 && h > 0).then_some((w, h));
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let chunk = &bytes[12..16];
    if chunk == b"VP8X" && bytes.len() >= 30 {
        let w =
            1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
        let h =
            1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
        return Some((w, h));
    }
    if chunk == b"VP8 " && bytes.len() >= 30 && bytes[23..26] == [0x9D, 0x01, 0x2A] {
        let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
        let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
        return (w > 0 && h > 0).then_some((w, h));
    }
    if chunk == b"VP8L" && bytes.len() >= 25 && bytes[20] == 0x2F {
        let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
        let w = (bits & 0x3FFF) + 1;
        let h = ((bits >> 14) & 0x3FFF) + 1;
        return Some((w, h));
    }
    None
}

/// Formats image chip metadata (`"1280×720 · png · 48 KB"`).
pub fn format_image_meta(dimensions: Option<(u32, u32)>, mime: &str, byte_len: usize) -> String {
    let fmt = mime.strip_prefix("image/").unwrap_or(mime);
    let fmt = fmt.strip_suffix("+xml").unwrap_or(fmt);
    let size = format_byte_size(byte_len as u64);
    match dimensions {
        Some((w, h)) => format!("{w}×{h} · {fmt} · {size}"),
        None => format!("{fmt} · {size}"),
    }
}

/// Formats chip metadata of a file whose type is not known (`"14 KB · file"` or `"folder"`).
pub fn format_file_meta(size_bytes: Option<u64>, is_dir: bool) -> String {
    meta_label(
        size_bytes,
        is_dir.then_some(pled_harness_types::FileKind::Dir),
    )
}

/// Returns `true` when pasted plain text should be wrapped into an editable file chip.
pub fn should_wrap_paste(text: &str) -> bool {
    text.lines().take(PASTE_WRAP_MIN_LINES).count() >= PASTE_WRAP_MIN_LINES
        || text.chars().take(PASTE_WRAP_MIN_CHARS).count() >= PASTE_WRAP_MIN_CHARS
}

/// Normalizes CRLF and lone CR line endings to LF.
pub fn normalize_pasted_text(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_owned()
    }
}

/// Counts logical lines in UTF-8 text (`0` for empty input).
pub fn count_text_lines(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// Formats pasted-text chip metadata (`"42 lines · 2 KB"`).
pub fn format_pasted_meta(line_count: usize, byte_len: usize) -> String {
    t!(
        "composer-attach-pasted-meta",
        lines = line_count,
        size = format_byte_size(byte_len as u64)
    )
}

/// Formats a byte count into `B` / `KB` / `MB` / `GB`.
pub fn format_byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        t!("composer-size-bytes", value = bytes)
    } else if bytes < 1024 * 1024 {
        let kb = (bytes + 512) / 1024;
        t!("composer-size-kb", value = kb)
    } else if bytes < 1024 * 1024 * 1024 {
        let mb = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0));
        t!("composer-size-mb", value = mb)
    } else {
        let gb = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0 * 1024.0));
        t!("composer-size-gb", value = gb)
    }
}
