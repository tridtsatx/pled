//! Lines for the progress parser. Transfer tools redraw one line with `\r` and
//! never print a `\n` until they finish, so a `\n`-only reader would see a
//! single progress update at the very end. Here a line ends at `\n` or `\r`.
//! This is only for parsing: the spool, the buffer and the live tail keep the
//! stream's own bytes.

/// A line longer than this is cut and handed on; a progress line is short.
const MAX_LINE: usize = 4096;

#[derive(Debug, Default)]
pub(crate) struct ParseLines {
    acc: Vec<u8>,
}

impl ParseLines {
    /// Feed a chunk; returns the non-empty lines it completed.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        for &byte in chunk {
            if byte == b'\n' || byte == b'\r' {
                self.flush(&mut lines);
            } else {
                self.acc.push(byte);
                if self.acc.len() >= MAX_LINE {
                    self.flush(&mut lines);
                }
            }
        }
        lines
    }

    /// What is held when the stream ends.
    pub(crate) fn finish(&mut self) -> Option<String> {
        let mut lines = Vec::new();
        self.flush(&mut lines);
        lines.pop()
    }

    fn flush(&mut self, lines: &mut Vec<String>) {
        if self.acc.is_empty() {
            return;
        }
        let line = String::from_utf8_lossy(&self.acc).trim().to_owned();
        self.acc.clear();
        if !line.is_empty() {
            lines.push(line);
        }
    }
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod lines_tests;
