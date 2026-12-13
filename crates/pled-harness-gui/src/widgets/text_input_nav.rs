//! Character, word, and logical-line navigation helpers for [`super::buffer::TextBuffer`].

use super::buffer::{TextBuffer, clamp_char_boundary};

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordClass {
    Whitespace,
    Word,
    Punct,
}

fn char_word_class(ch: char) -> WordClass {
    if ch.is_whitespace() {
        WordClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        WordClass::Word
    } else {
        WordClass::Punct
    }
}

fn byte_at_char_col(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(idx, _)| idx)
}

impl TextBuffer {
    /// Previous UTF-8 character boundary before `offset`.
    pub fn previous_boundary(&self, offset: usize) -> usize {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.content[..clamped]
            .char_indices()
            .next_back()
            .map_or(0, |(idx, _)| idx)
    }

    /// Next UTF-8 character boundary after `offset`.
    pub fn next_boundary(&self, offset: usize) -> usize {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.content[clamped..]
            .chars()
            .next()
            .map_or(self.content.len(), |ch| clamped + ch.len_utf8())
    }

    /// Previous word boundary before `offset` (for Ctrl+Left / Ctrl+Backspace).
    pub fn previous_word_boundary(&self, offset: usize) -> usize {
        let mut pos = clamp_char_boundary(&self.content, offset);
        if pos == 0 {
            return 0;
        }
        if self.content[..pos].ends_with('\n') {
            return pos - 1;
        }
        while pos > 0 {
            let Some((idx, ch)) = self.content[..pos].char_indices().next_back() else {
                break;
            };
            if ch.is_whitespace() && ch != '\n' {
                pos = idx;
            } else {
                break;
            }
        }
        if pos == 0 || self.content[..pos].ends_with('\n') {
            return pos;
        }
        let Some((idx, ch)) = self.content[..pos].char_indices().next_back() else {
            return 0;
        };
        let target_class = char_word_class(ch);
        pos = idx;
        while pos > 0 {
            let Some((prev_idx, prev_ch)) = self.content[..pos].char_indices().next_back() else {
                break;
            };
            if char_word_class(prev_ch) == target_class {
                pos = prev_idx;
            } else {
                break;
            }
        }
        pos
    }

    /// Next word boundary after `offset` (for Ctrl+Right / Ctrl+Delete).
    pub fn next_word_boundary(&self, offset: usize) -> usize {
        let mut pos = clamp_char_boundary(&self.content, offset);
        let len = self.content.len();
        if pos >= len {
            return len;
        }
        if self.content[pos..].starts_with('\n') {
            return pos + 1;
        }
        while pos < len {
            let Some(ch) = self.content[pos..].chars().next() else {
                break;
            };
            if ch.is_whitespace() && ch != '\n' {
                pos += ch.len_utf8();
            } else {
                break;
            }
        }
        if pos >= len || self.content[pos..].starts_with('\n') {
            return pos;
        }
        let Some(ch) = self.content[pos..].chars().next() else {
            return len;
        };
        let target_class = char_word_class(ch);
        pos += ch.len_utf8();
        while pos < len {
            let Some(next_ch) = self.content[pos..].chars().next() else {
                break;
            };
            if char_word_class(next_ch) == target_class {
                pos += next_ch.len_utf8();
            } else {
                break;
            }
        }
        pos
    }

    /// Start UTF-8 byte offset of the logical (`\n`-delimited) line containing `offset`.
    pub fn line_start(&self, offset: usize) -> usize {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.content[..clamped].rfind('\n').map_or(0, |nl| nl + 1)
    }

    /// End UTF-8 byte offset of the logical line containing `offset` (before `\n` or at EOF).
    pub fn line_end(&self, offset: usize) -> usize {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.content[clamped..]
            .find('\n')
            .map_or(self.content.len(), |rel| clamped + rel)
    }

    /// Moves one logical line up preserving `goal_col` (fallback when visual layout is absent).
    /// Returns `(new_offset, resolved_goal_col)`.
    pub fn logical_line_up(&self, offset: usize, goal_col: Option<usize>) -> (usize, usize) {
        let clamped = clamp_char_boundary(&self.content, offset);
        let cur_start = self.line_start(clamped);
        let col = goal_col.unwrap_or_else(|| self.content[cur_start..clamped].chars().count());
        if cur_start == 0 {
            return (0, col);
        }
        let prev_end = cur_start - 1;
        let prev_start = self.line_start(prev_end);
        let target = byte_at_char_col(&self.content[prev_start..prev_end], col);
        (prev_start + target, col)
    }

    /// Moves one logical line down preserving `goal_col` (fallback when visual layout is absent).
    /// Returns `(new_offset, resolved_goal_col)`.
    pub fn logical_line_down(&self, offset: usize, goal_col: Option<usize>) -> (usize, usize) {
        let clamped = clamp_char_boundary(&self.content, offset);
        let cur_start = self.line_start(clamped);
        let cur_end = self.line_end(clamped);
        let col = goal_col.unwrap_or_else(|| self.content[cur_start..clamped].chars().count());
        if cur_end >= self.content.len() {
            return (self.content.len(), col);
        }
        let next_start = cur_end + 1;
        let next_end = self.line_end(next_start);
        let target = byte_at_char_col(&self.content[next_start..next_end], col);
        (next_start + target, col)
    }
}
