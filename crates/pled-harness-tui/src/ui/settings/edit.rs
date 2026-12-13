//! The one-line text input a number or string row opens in place of its value.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Longest buffer the input accepts. Config values are routes, paths and
/// numbers; anything past this is a paste gone wrong, not a setting.
pub const MAX_CHARS: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub buffer: String,
    /// Cursor, in characters.
    pub cursor: usize,
}

/// What a key did to the input.
#[derive(Clone, Debug, PartialEq)]
pub enum EditKey {
    /// Still editing.
    Continue,
    /// `Enter`: the buffer is handed back for validation.
    Submit(String),
    /// `Esc`: the value stays as it was.
    Cancel,
}

impl Edit {
    pub fn new(buffer: String) -> Self {
        let cursor = buffer.chars().count();
        Self { buffer, cursor }
    }

    /// Insert `text` at the cursor, up to [`MAX_CHARS`].
    pub fn insert(&mut self, text: &str) {
        let room = MAX_CHARS.saturating_sub(self.buffer.chars().count());
        let text: String = text.chars().take(room).collect();
        let byte = char_byte(&self.buffer, self.cursor);
        self.buffer.insert_str(byte, &text);
        self.cursor += text.chars().count();
    }

    pub fn on_key(&mut self, key: KeyEvent) -> EditKey {
        let length = self.buffer.chars().count();
        match key.code {
            KeyCode::Enter => return EditKey::Submit(std::mem::take(&mut self.buffer)),
            KeyCode::Esc => return EditKey::Cancel,
            KeyCode::Backspace if self.cursor > 0 => {
                let byte = char_byte(&self.buffer, self.cursor - 1);
                self.buffer.remove(byte);
                self.cursor -= 1;
            }
            KeyCode::Delete if self.cursor < length => {
                let byte = char_byte(&self.buffer, self.cursor);
                self.buffer.remove(byte);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(length),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = length,
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.buffer.clear();
                self.cursor = 0;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                let mut utf8 = [0; 4];
                self.insert(c.encode_utf8(&mut utf8));
            }
            _ => {}
        }
        EditKey::Continue
    }
}

/// Byte offset of the `index`-th character of `s`.
fn char_byte(s: &str, index: usize) -> usize {
    s.char_indices().nth(index).map_or(s.len(), |(b, _)| b)
}
