//! BERT-style WordPiece tokenizer read from a Hugging Face `tokenizer.json`, enough for
//! the model2vec "potion" English models: `BertNormalizer` (clean text, space out CJK,
//! strip accents, lowercase) -> `BertPreTokenizer` (whitespace and punctuation) ->
//! `WordPiece` (greedy longest match, `##` continuations). Other tokenizer pipelines (the
//! multilingual models use SentencePiece Unigram) are refused up front, never approximated.
//!
//! Like model2vec, no special tokens are added and the unknown token contributes nothing.

use std::collections::HashMap;

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::LocalError;

pub(crate) struct WordPiece {
    vocab: HashMap<String, u32>,
    prefix: String,
    unk: Option<u32>,
    max_word_chars: usize,
    lowercase: bool,
    strip_accents: bool,
    clean_text: bool,
    chinese_chars: bool,
}

fn unsupported(what: &str) -> LocalError {
    LocalError::Model(format!("tokenizer.json: unsupported {what}"))
}

impl WordPiece {
    pub(crate) fn from_json(bytes: &[u8]) -> Result<Self, LocalError> {
        let j: Value = serde_json::from_slice(bytes)
            .map_err(|e| LocalError::Model(format!("tokenizer.json: {e}")))?;
        let model = j
            .get("model")
            .ok_or_else(|| unsupported("layout (no model)"))?;
        if model.get("type").and_then(Value::as_str) != Some("WordPiece") {
            return Err(unsupported("model type (only WordPiece)"));
        }
        let norm = j.get("normalizer").filter(|n| !n.is_null());
        let norm_type = norm.and_then(|n| n.get("type")).and_then(Value::as_str);
        if norm_type != Some("BertNormalizer") {
            return Err(unsupported("normalizer (only BertNormalizer)"));
        }
        let pre = j.pointer("/pre_tokenizer/type").and_then(Value::as_str);
        if pre != Some("BertPreTokenizer") {
            return Err(unsupported("pre-tokenizer (only BertPreTokenizer)"));
        }
        let flag = |key: &str| norm.and_then(|n| n.get(key)).and_then(Value::as_bool);
        let lowercase = flag("lowercase").unwrap_or(true);
        let vocab: HashMap<String, u32> = model
            .get("vocab")
            .and_then(Value::as_object)
            .ok_or_else(|| unsupported("layout (no vocab)"))?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), u32::try_from(v.as_u64()?).ok()?)))
            .collect();
        if vocab.is_empty() {
            return Err(unsupported("layout (empty vocab)"));
        }
        let unk = model
            .get("unk_token")
            .and_then(Value::as_str)
            .and_then(|t| vocab.get(t).copied());
        Ok(Self {
            prefix: model
                .get("continuing_subword_prefix")
                .and_then(Value::as_str)
                .unwrap_or("##")
                .to_string(),
            max_word_chars: model
                .get("max_input_chars_per_word")
                .and_then(Value::as_u64)
                .map_or(100, |n| n as usize),
            unk,
            lowercase,
            // `strip_accents: null` follows `lowercase`, as in the reference tokenizer.
            strip_accents: flag("strip_accents").unwrap_or(lowercase),
            clean_text: flag("clean_text").unwrap_or(true),
            chinese_chars: flag("handle_chinese_chars").unwrap_or(true),
            vocab,
        })
    }

    /// One past the largest id in the vocabulary.
    pub(crate) fn id_bound(&self) -> usize {
        self.vocab.values().max().map_or(0, |m| *m as usize + 1)
    }

    /// Token ids of `text`, unknown words dropped.
    pub(crate) fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        for word in self.normalize(text).split_whitespace() {
            self.pre_tokenize(word, &mut |piece| self.wordpiece(piece, &mut ids));
        }
        ids
    }

    fn normalize(&self, text: &str) -> String {
        let mut cleaned = String::with_capacity(text.len() + 8);
        for c in text.chars() {
            if self.clean_text && (c == '\0' || c == '\u{fffd}' || is_control(c)) {
                continue;
            }
            if self.clean_text && c.is_whitespace() {
                cleaned.push(' ');
            } else if self.chinese_chars && is_cjk(c) {
                cleaned.push(' ');
                cleaned.push(c);
                cleaned.push(' ');
            } else {
                cleaned.push(c);
            }
        }
        let stripped: String = if self.strip_accents {
            cleaned.nfd().filter(|c| !is_combining_mark(*c)).collect()
        } else {
            cleaned
        };
        if self.lowercase {
            stripped.to_lowercase()
        } else {
            stripped
        }
    }

    /// Split a whitespace-free word at punctuation; every punctuation char is its own piece.
    fn pre_tokenize(&self, word: &str, emit: &mut impl FnMut(&str)) {
        let mut start = 0;
        for (i, c) in word.char_indices() {
            if is_punctuation(c) {
                if start < i {
                    emit(&word[start..i]);
                }
                emit(&word[i..i + c.len_utf8()]);
                start = i + c.len_utf8();
            }
        }
        if start < word.len() {
            emit(&word[start..]);
        }
    }

    /// Greedy longest-match-first; a word with an unmatched stretch yields no ids at all.
    fn wordpiece(&self, word: &str, out: &mut Vec<u32>) {
        let chars: Vec<(usize, char)> = word.char_indices().collect();
        if chars.len() > self.max_word_chars {
            return;
        }
        let mut found: Vec<u32> = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let mut end = chars.len();
            let mut hit = None;
            while start < end {
                let from = chars[start].0;
                let to = chars.get(end).map_or(word.len(), |c| c.0);
                let piece = &word[from..to];
                let id = if start == 0 {
                    self.vocab.get(piece)
                } else {
                    self.vocab.get(&format!("{}{piece}", self.prefix))
                };
                if let Some(id) = id {
                    hit = Some(*id);
                    break;
                }
                end -= 1;
            }
            match hit {
                Some(id) => {
                    found.push(id);
                    start = end;
                }
                None => return,
            }
        }
        out.extend(found.into_iter().filter(|id| Some(*id) != self.unk));
    }
}

fn is_control(c: char) -> bool {
    // Tab, newline and carriage return count as whitespace, not control.
    c.is_control() && !matches!(c, '\t' | '\n' | '\r')
}

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

/// ASCII punctuation and symbols, plus the common Unicode punctuation blocks.
// ponytail: Unicode category P* approximated by block ranges (no category table in std);
// a rare exotic punctuation mark stays inside its word. Upgrade: a category crate.
fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(u32::from(c),
            0x00A1 | 0x00A7 | 0x00AB | 0x00B6 | 0x00B7 | 0x00BB | 0x00BF
            | 0x2010..=0x2027 | 0x2030..=0x205E | 0x3001..=0x3003 | 0x3008..=0x3011
            | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}
