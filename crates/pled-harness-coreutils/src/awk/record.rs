//! The current record (`$0`) and its fields.

use std::rc::Rc;

use regex::Regex;

use super::interp::Config;
use super::regex::RegexCache;
use super::value::Value;

/// Most fields a record may have (`$(1e9) = x` must not allocate gigabytes).
const MAX_FIELDS: usize = 1 << 20;

pub(super) struct Record {
    text: Rc<str>,
    fields: Vec<Rc<str>>,
    split_done: bool,
    text_valid: bool,
    /// `FS` and paragraph mode as they were when the record was read.
    fs: Rc<str>,
    paragraph: bool,
}

impl Record {
    pub fn new(fs: Rc<str>) -> Self {
        Self {
            text: Rc::from(""),
            fields: Vec::new(),
            split_done: true,
            text_valid: true,
            fs,
            paragraph: false,
        }
    }

    /// Install a new record; fields are split lazily with the current `FS`.
    pub fn set(&mut self, text: Rc<str>, cfg: &Config) {
        self.text = text;
        self.fields.clear();
        self.split_done = false;
        self.text_valid = true;
        self.fs = cfg.fs.clone();
        self.paragraph = cfg.rs.is_empty();
    }

    fn ensure_split(&mut self, rx: &mut RegexCache) -> Result<(), String> {
        if !self.split_done {
            self.fields = split_fields(&self.text, &self.fs, self.paragraph, rx)?;
            self.split_done = true;
        }
        Ok(())
    }

    pub fn nf(&mut self, rx: &mut RegexCache) -> Result<usize, String> {
        self.ensure_split(rx)?;
        Ok(self.fields.len())
    }

    /// `$0`, rebuilt with `OFS` if a field changed.
    pub fn text(&mut self, cfg: &Config) -> Rc<str> {
        if !self.text_valid {
            let joined: Vec<&str> = self.fields.iter().map(|f| &**f).collect();
            self.text = Rc::from(joined.join(&cfg.ofs));
            self.text_valid = true;
        }
        self.text.clone()
    }

    pub fn field(
        &mut self,
        index: usize,
        cfg: &Config,
        rx: &mut RegexCache,
    ) -> Result<Value, String> {
        if index == 0 {
            return Ok(Value::from_input(self.text(cfg)));
        }
        self.ensure_split(rx)?;
        Ok(match self.fields.get(index - 1) {
            Some(f) => Value::from_input(f.clone()),
            None => Value::Uninit,
        })
    }

    pub fn set_field(
        &mut self,
        index: usize,
        text: Rc<str>,
        cfg: &Config,
        rx: &mut RegexCache,
    ) -> Result<(), String> {
        if index == 0 {
            self.set(text, cfg);
            return Ok(());
        }
        if index > MAX_FIELDS {
            return Err(format!("field index {index} is too large"));
        }
        self.ensure_split(rx)?;
        if self.fields.len() < index {
            self.fields.resize(index, Rc::from(""));
        }
        self.fields[index - 1] = text;
        self.text_valid = false;
        Ok(())
    }

    pub fn set_nf(&mut self, n: f64, rx: &mut RegexCache) -> Result<(), String> {
        if n < 0.0 || n > MAX_FIELDS as f64 {
            return Err(format!("NF set to an invalid value {n}"));
        }
        self.ensure_split(rx)?;
        self.fields.resize(n as usize, Rc::from(""));
        self.text_valid = false;
        Ok(())
    }
}

/// Split `text` by `fs` the way awk splits records and `split()` strings: `" "` splits on
/// runs of blanks, one other character splits literally, longer values are regular
/// expressions, and the empty string gives one field per character. In paragraph mode a
/// newline separates fields too.
pub(super) fn split_fields(
    text: &str,
    fs: &str,
    paragraph: bool,
    rx: &mut RegexCache,
) -> Result<Vec<Rc<str>>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let to_rc = |s: &str| Rc::<str>::from(s);
    if fs == " " {
        return Ok(text
            .split([' ', '\t', '\n'])
            .filter(|f| !f.is_empty())
            .map(to_rc)
            .collect());
    }
    if fs.is_empty() {
        return Ok(text.chars().map(|c| Rc::from(c.to_string())).collect());
    }
    let mut chars = fs.chars();
    if let (Some(sep), None) = (chars.next(), chars.next())
        && sep != '\\'
    {
        return Ok(if paragraph {
            text.split([sep, '\n']).map(to_rc).collect()
        } else {
            text.split(sep).map(to_rc).collect()
        });
    }
    let pattern = if paragraph {
        format!("(?:{fs})|\\n")
    } else {
        fs.to_string()
    };
    Ok(split_regex(text, &*rx.get(&pattern)?))
}

/// Split `text` at the non-empty matches of `re`.
pub(super) fn split_regex(text: &str, re: &Regex) -> Vec<Rc<str>> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut fields = Vec::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        if m.is_empty() {
            continue;
        }
        fields.push(Rc::from(&text[last..m.start()]));
        last = m.end();
    }
    fields.push(Rc::from(&text[last..]));
    fields
}
