//! Records of an input held in memory, separated as `RS` says.

use std::rc::Rc;

use regex::Regex;

/// How records are separated, from the value of `RS`.
pub(super) enum RsMode {
    Newline,
    Char(char),
    Paragraph,
    Regex(Rc<Regex>),
}

/// An input held in memory.
pub(super) struct Source {
    text: String,
    pos: usize,
}

impl Source {
    pub fn new(bytes: &[u8]) -> Self {
        Self {
            text: String::from_utf8_lossy(bytes).into_owned(),
            pos: 0,
        }
    }

    pub fn read_record(&mut self, mode: &RsMode) -> Option<String> {
        if let RsMode::Paragraph = mode {
            while self.text.as_bytes().get(self.pos) == Some(&b'\n') {
                self.pos += 1;
            }
        }
        if self.pos >= self.text.len() {
            return None;
        }
        let rest = &self.text[self.pos..];
        let (end, next) = match mode {
            RsMode::Newline => match rest.find('\n') {
                Some(i) => (i, i + 1),
                None => (rest.len(), rest.len()),
            },
            RsMode::Char(c) => match rest.find(*c) {
                Some(i) => (i, i + c.len_utf8()),
                None => (rest.len(), rest.len()),
            },
            RsMode::Paragraph => match rest.find("\n\n") {
                Some(i) => (i, i + 2),
                None => (rest.trim_end_matches('\n').len(), rest.len()),
            },
            RsMode::Regex(re) => match re.find_iter(rest).find(|m| !m.is_empty()) {
                Some(m) => (m.start(), m.end()),
                None => (rest.len(), rest.len()),
            },
        };
        let mut record = &rest[..end];
        if let RsMode::Newline = mode {
            // Text files from Windows: CRLF is a line break.
            record = record.strip_suffix('\r').unwrap_or(record);
        }
        let record = record.to_string();
        self.pos += next;
        Some(record)
    }
}
