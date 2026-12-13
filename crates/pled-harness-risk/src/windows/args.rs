//! The words after a Windows command, split into operands and options.
//!
//! Two grammars: external programs and `cmd` builtins take `/s`, `/w:DIR` (and
//! `-s`); PowerShell cmdlets take `-Recurse`, `-Path X`, `-Path:X`, with
//! unambiguous prefixes (`-r`, `-rec`).

use crate::tokenize::Token;

/// Operands and options of one command.
pub(super) struct Args<'a> {
    pub(super) operands: Vec<&'a str>,
    /// Lowercase option names with their attached value (`/w:DIR`).
    pub(super) options: Vec<(String, Option<&'a str>)>,
}

impl<'a> Args<'a> {
    /// An option named `full`, or (PowerShell) an unambiguous abbreviation of
    /// it at least `min` letters long, is given.
    pub(super) fn flag(&self, full: &str, min: usize) -> bool {
        self.find(full, min).is_some()
    }

    /// The attached value of that option (`/w:DIR`).
    pub(super) fn value(&self, full: &str, min: usize) -> Option<&'a str> {
        self.find(full, min).and_then(|(_, value)| *value)
    }

    fn find(&self, full: &str, min: usize) -> Option<&(String, Option<&'a str>)> {
        self.options
            .iter()
            .find(|(name, _)| name.len() >= min && full.starts_with(name.as_str()))
    }
}

/// `/name`, `-name`, `/name:value`: an option word. A path (`/c/x`, `-1`) is
/// not one.
fn switch_of(word: &str) -> Option<(String, Option<&str>)> {
    let body = word.strip_prefix('/').or_else(|| word.strip_prefix('-'))?;
    let (name, value) = match body.split_once(':') {
        Some((name, value)) => (name, Some(value)),
        None => (body, None),
    };
    let starts = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '?');
    let valid = starts
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '?' | '_' | '-'));
    valid.then(|| (name.to_ascii_lowercase(), value))
}

/// `cmd` and external programs.
pub(super) fn cmd(args: &[Token]) -> Args<'_> {
    let mut parsed = Args {
        operands: Vec::new(),
        options: Vec::new(),
    };
    for word in args {
        match switch_of(&word.text) {
            Some(option) => parsed.options.push(option),
            None => parsed.operands.push(&word.text),
        }
    }
    parsed
}

/// Parameters that take a path (the operands the cmdlet acts on).
fn takes_path(name: &str) -> bool {
    (name.len() >= 2 && "path".starts_with(name))
        || "literalpath".starts_with(name)
        || (name.len() >= 4 && "filepath".starts_with(name))
        || (name.len() >= 3 && "destination".starts_with(name))
        || matches!(name, "pspath" | "lp")
}

/// Other parameters that take a value, so the word after them is no operand.
fn takes_value(name: &str) -> bool {
    const VALUES: &[&str] = &[
        "filter",
        "include",
        "exclude",
        "credential",
        "stream",
        "encoding",
        "value",
        "name",
        "newname",
        "itemtype",
        "type",
        "propertytype",
        "erroraction",
        "warningaction",
        "informationaction",
        "errorvariable",
        "warningvariable",
        "informationvariable",
        "outvariable",
        "outbuffer",
        "pipelinevariable",
        "width",
    ];
    matches!(
        name,
        "ea" | "wa" | "ia" | "ev" | "wv" | "iv" | "ov" | "ob" | "pv"
    ) || (name.len() >= 2 && VALUES.iter().any(|full| full.starts_with(name)))
}

/// PowerShell cmdlets: a parameter, with its value when it takes one. The
/// value of a path parameter is an operand; any word that is not a known
/// parameter's value is one too, so an unknown parameter never hides a target.
pub(super) fn powershell(args: &[Token]) -> Args<'_> {
    let mut parsed = Args {
        operands: Vec::new(),
        options: Vec::new(),
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        let parameter = text
            .strip_prefix('-')
            .filter(|body| body.starts_with(|c: char| c.is_ascii_alphabetic()));
        let Some(body) = parameter else {
            parsed.operands.push(text);
            continue;
        };
        let (name, attached) = match body.split_once(':') {
            Some((name, value)) => (name.to_ascii_lowercase(), Some(value)),
            None => (body.to_ascii_lowercase(), None),
        };
        let path = takes_path(&name);
        let value = match attached {
            Some(value) => Some(value),
            None if path || takes_value(&name) => words.next().map(|next| next.text.as_str()),
            None => None,
        };
        if path && let Some(value) = value {
            parsed.operands.push(value);
        }
        parsed.options.push((name, value.filter(|_| !path)));
    }
    parsed
}
