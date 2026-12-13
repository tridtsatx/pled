//! Bounded output buffer shared by the directory walkers.

use crate::{MAX_OUTPUT_BYTES, UtilOutput};

/// Byte sink that stops accepting data after [`MAX_OUTPUT_BYTES`].
pub(crate) struct FilePrinter {
    data: Vec<u8>,
    truncated: bool,
}

impl FilePrinter {
    pub(crate) fn new() -> Self {
        Self {
            data: Vec::new(),
            truncated: false,
        }
    }

    /// Append `text` and the record terminator `separator` (`\n`, or `\0` for `-print0`).
    pub(crate) fn push(&mut self, text: &str, separator: char) {
        if self.truncated {
            return;
        }
        let needed = text.len() + separator.len_utf8();
        if self.data.len() + needed > MAX_OUTPUT_BYTES {
            self.truncated = true;
            return;
        }
        self.data.extend_from_slice(text.as_bytes());
        let mut buf = [0u8; 4];
        self.data
            .extend_from_slice(separator.encode_utf8(&mut buf).as_bytes());
    }

    pub(crate) fn into_output(self) -> UtilOutput {
        let mut out = UtilOutput::ok(self.data);
        if self.truncated {
            out.truncated = true;
            out.stderr = format!("find: output truncated at {} bytes\n", out.stdout.len());
        }
        out
    }
}
