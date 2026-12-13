//! Awk values (number, string, numeric string, uninitialized) and associative arrays.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

/// Most elements one array may hold.
pub(super) const MAX_ARRAY_ELEMENTS: usize = 1 << 21;

#[derive(Clone, Debug)]
pub(super) enum Value {
    Uninit,
    Num(f64),
    Str(Rc<str>),
    /// Text from input that looks like a number: compares as a number.
    StrNum(Rc<str>, f64),
}

impl Value {
    pub fn str(s: &str) -> Value {
        Value::Str(Rc::from(s))
    }

    /// A value read from input (fields, `getline`, `-v`, `ARGV`, `split`): numeric if it looks so.
    pub fn from_input(s: Rc<str>) -> Value {
        match looks_numeric(&s) {
            Some(n) => Value::StrNum(s, n),
            None => Value::Str(s),
        }
    }

    pub fn bool(b: bool) -> Value {
        Value::Num(if b { 1.0 } else { 0.0 })
    }

    pub fn to_num(&self) -> f64 {
        match self {
            Value::Uninit => 0.0,
            Value::Num(n) | Value::StrNum(_, n) => *n,
            Value::Str(s) => str_to_num(s),
        }
    }

    pub fn to_bool(&self) -> bool {
        match self {
            Value::Uninit => false,
            Value::Num(n) | Value::StrNum(_, n) => *n != 0.0,
            Value::Str(s) => !s.is_empty(),
        }
    }

    /// String form; non-integral numbers use `convfmt`.
    pub fn to_str(&self, convfmt: &str) -> Rc<str> {
        match self {
            Value::Uninit => Rc::from(""),
            Value::Str(s) | Value::StrNum(s, _) => s.clone(),
            Value::Num(n) => Rc::from(num_to_string(*n, convfmt)),
        }
    }

    fn is_numeric(&self) -> bool {
        matches!(self, Value::Uninit | Value::Num(_) | Value::StrNum(..))
    }
}

/// Number to text: integers print as integers, the rest through `fmt` (`CONVFMT`/`OFMT`).
pub(super) fn num_to_string(n: f64, fmt: &str) -> String {
    if n.is_nan() {
        return if n.is_sign_negative() { "-nan" } else { "nan" }.into();
    }
    if n.is_infinite() {
        return if n < 0.0 { "-inf" } else { "inf" }.into();
    }
    if n == n.trunc() && n.abs() < 1e18 {
        return format!("{}", n as i64);
    }
    // The inner CONVFMT is fixed so a `%s` format cannot recurse.
    match super::format::sprintf(fmt, &[Value::Num(n)], "%.6g") {
        Ok(s) => s,
        Err(_) => format!("{n}"),
    }
}

/// Compare two values: numerically when both are numeric, else as strings.
pub(super) fn compare(a: &Value, b: &Value, convfmt: &str) -> Option<Ordering> {
    if a.is_numeric() && b.is_numeric() {
        a.to_num().partial_cmp(&b.to_num())
    } else {
        Some(a.to_str(convfmt).cmp(&b.to_str(convfmt)))
    }
}

fn is_blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// End offset of the decimal number starting at `s[0]`, or `None` if there is none.
fn scan_number(s: &[u8]) -> Option<usize> {
    let mut i = 0;
    if matches!(s.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits_start = i;
    while s.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - digits_start;
    if s.get(i) == Some(&b'.') {
        i += 1;
        let frac = i;
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - frac;
    }
    if digits == 0 {
        return None;
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(s.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if s.get(j).is_some_and(u8::is_ascii_digit) {
            while s.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            i = j;
        }
    }
    Some(i)
}

/// Numeric value of the longest numeric prefix (after blanks); 0 when there is none.
pub(super) fn str_to_num(s: &str) -> f64 {
    let bytes = s.as_bytes();
    let start = bytes
        .iter()
        .position(|b| !is_blank(*b))
        .unwrap_or(bytes.len());
    match scan_number(&bytes[start..]) {
        Some(end) => s[start..start + end].parse().unwrap_or(0.0),
        None => 0.0,
    }
}

/// `Some(n)` when the whole text (ignoring surrounding blanks) is a number.
pub(super) fn looks_numeric(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(|b| !is_blank(*b))?;
    let end = bytes.iter().rposition(|b| !is_blank(*b))? + 1;
    let body = &bytes[start..end];
    if scan_number(body)? == body.len() {
        s[start..end].parse().ok()
    } else {
        None
    }
}

pub(super) type ArrRef = Rc<RefCell<Array>>;

/// Insertion-ordered associative array (`for (k in a)` walks in insertion order).
#[derive(Default)]
pub(super) struct Array {
    index: HashMap<Rc<str>, usize>,
    entries: Vec<Option<(Rc<str>, Value)>>,
}

impl Array {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        let &i = self.index.get(key)?;
        self.entries[i].as_ref().map(|(_, v)| v)
    }

    /// The element for `key`, created uninitialized; `None` when the array is full.
    pub fn entry(&mut self, key: &str) -> Option<&mut Value> {
        let i = match self.index.get(key) {
            Some(&i) => i,
            None => {
                if self.index.len() >= MAX_ARRAY_ELEMENTS {
                    return None;
                }
                let key: Rc<str> = Rc::from(key);
                self.entries.push(Some((key.clone(), Value::Uninit)));
                self.index.insert(key, self.entries.len() - 1);
                self.entries.len() - 1
            }
        };
        self.entries[i].as_mut().map(|(_, v)| v)
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(i) = self.index.remove(key) {
            self.entries[i] = None;
            if self.entries.len() > 32 && self.entries.len() > 2 * self.index.len() {
                self.compact();
            }
        }
    }

    pub fn clear(&mut self) {
        self.index.clear();
        self.entries.clear();
    }

    pub fn keys(&self) -> Vec<Rc<str>> {
        self.entries
            .iter()
            .flatten()
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        for (i, entry) in self.entries.iter().enumerate() {
            if let Some((key, _)) = entry {
                self.index.insert(key.clone(), i);
            }
        }
    }
}
