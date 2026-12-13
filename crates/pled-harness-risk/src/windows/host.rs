//! Programs that hand a command line to another shell: `cmd /c`,
//! `powershell -Command` / `-EncodedCommand`, `wsl`, `start`, and PowerShell's
//! `Invoke-Expression` / `Start-Process`. What they run is judged in its own
//! grammar ([`super::Dialect`]) and, for `wsl`, on Linux.

use super::{Dialect, Payload};
use crate::tokenize::Token;
use crate::wrappers::Inner;

/// What the Windows program `name` (see [`Token::command_name`]) runs, when it
/// hands something over.
pub(crate) fn host<'a>(name: &str, args: &'a [Token]) -> Option<Inner<'a>> {
    Some(match name {
        "cmd" => cmd(args),
        "powershell" | "pwsh" => powershell(args),
        "wsl" => wsl(args),
        // `start [title] [/options] command args`: any word may be the command.
        "start" => Inner::Opaque(args),
        "invoke-expression" | "iex" => invoke_expression(args),
        "start-process" | "saps" => start_process(args),
        _ => return None,
    })
}

/// `cmd [/options] /c|/k|/r string`: the string is the rest of the line.
/// Spawned with several arguments, they are joined with the quotes cmd needs
/// to see them whole; a lone argument is the string as it is.
fn cmd(args: &[Token]) -> Inner<'_> {
    let at = args
        .iter()
        .position(|t| matches!(t.text.to_ascii_lowercase().as_str(), "/c" | "/k" | "/r"));
    let Some(rest) = at.map(|at| &args[at + 1..]).filter(|rest| !rest.is_empty()) else {
        // An interactive `cmd` reads its commands at run time.
        return Inner::Nothing;
    };
    let source = match rest {
        [only] => only.text.clone(),
        many => many
            .iter()
            .map(|t| {
                if t.text.contains(char::is_whitespace) {
                    format!("\"{}\"", t.text)
                } else {
                    t.text.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    Inner::Payloads(vec![Payload::windows(Dialect::Cmd, source)])
}

/// Options of `powershell.exe` / `pwsh` that take a value.
const VALUE_OPTIONS: &[&str] = &[
    "executionpolicy",
    "ep",
    "windowstyle",
    "version",
    "inputformat",
    "if",
    "outputformat",
    "of",
    "workingdirectory",
    "wd",
    "configurationname",
    "config",
    "settingsfile",
    "custompipename",
    "psconsolefile",
];

/// `-Command` (`-c`) takes the rest of the line as a script, `-EncodedCommand`
/// (`-e`, `-ec`) a base64 UTF-16LE one, `-File` a script file; a first word
/// that is no option is the command. Options abbreviate to any prefix.
fn powershell(args: &[Token]) -> Inner<'_> {
    let mut index = 0;
    while let Some(word) = args.get(index) {
        index += 1;
        let text = word.text.as_str();
        let Some(body) = text.strip_prefix('-').filter(|body| !body.is_empty()) else {
            // `-` (read the script from stdin) or a command given without `-Command`.
            return if text == "-" {
                Inner::Nothing
            } else {
                script(joined(&args[index - 1..]))
            };
        };
        let (name, attached) = match body.split_once(':') {
            Some((name, value)) => (name.to_ascii_lowercase(), Some(value)),
            None => (body.to_ascii_lowercase(), None),
        };
        let prefix_of = |full: &str| full.starts_with(name.as_str());
        let value = |index: &mut usize| match attached {
            Some(value) => Some(value),
            None => {
                *index += 1;
                args.get(*index - 1).map(|t| t.text.as_str())
            }
        };
        if prefix_of("command") {
            let rest = joined(&args[index..]);
            let source = match attached {
                Some(first) if rest.is_empty() => first.to_string(),
                Some(first) => format!("{first} {rest}"),
                None => rest,
            };
            return if source.trim() == "-" || source.is_empty() {
                Inner::Nothing
            } else {
                script(source)
            };
        }
        if name == "ec" || prefix_of("encodedcommand") {
            return match value(&mut index).and_then(decode_utf16le_base64) {
                Some(decoded) => script(decoded),
                // A payload that cannot be decoded may be anything.
                None => Inner::Unknown(
                    "`powershell -EncodedCommand` carries a payload that cannot be decoded, so \
                     what it runs cannot be checked"
                        .to_string(),
                ),
            };
        }
        if prefix_of("file") {
            // A script file: its contents are not on the line, as for `bash x.sh`.
            return Inner::Nothing;
        }
        if VALUE_OPTIONS
            .iter()
            .any(|full| full.starts_with(name.as_str()))
        {
            value(&mut index);
        }
    }
    Inner::Nothing
}

fn script<'a>(source: String) -> Inner<'a> {
    Inner::Payloads(vec![Payload::windows(Dialect::PowerShell, source)])
}

/// PowerShell joins the words after `-Command` with spaces, as they are.
fn joined(words: &[Token]) -> String {
    words
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `wsl [options] [--] [command args]`: the rest is a Linux command line.
fn wsl(args: &[Token]) -> Inner<'_> {
    let mut index = 0;
    while let Some(word) = args.get(index) {
        let text = word.text.as_str();
        index += 1;
        match text {
            "--unregister" => {
                return Inner::Unknown(
                    "`wsl --unregister` deletes a Linux distribution with every file in it"
                        .to_string(),
                );
            }
            "--" | "-e" | "--exec" | "-exec" => break,
            "-d" | "--distribution" | "-u" | "--user" | "--cd" | "--distribution-id"
            | "--shell-type" => index += 1,
            _ if text.starts_with('-') => {}
            _ => {
                index -= 1;
                break;
            }
        }
    }
    let rest = args.get(index..).unwrap_or_default();
    let source = match rest {
        [] => return Inner::Nothing,
        [only] => only.text.clone(),
        many => many
            .iter()
            .map(|t| {
                if t.text.contains(char::is_whitespace) {
                    format!("'{}'", t.text.replace('\'', r"'\''"))
                } else {
                    t.text.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    Inner::Payloads(vec![Payload::wsl(source)])
}

/// Markers of a string that fetches code from the network.
const DOWNLOADS: &[&str] = &[
    "downloadstring",
    "invoke-webrequest",
    "invoke-restmethod",
    "webclient",
    "http://",
    "https://",
];

/// The short names of `Invoke-WebRequest` / `Invoke-RestMethod`: words, not
/// parts of one (`-Confirm`).
const DOWNLOAD_ALIASES: &[&str] = &["iwr", "irm"];

fn has_word(text: &str, word: &str) -> bool {
    let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(name)
            && !text[at + word.len()..].chars().next().is_some_and(name)
    })
}

/// `Invoke-Expression STRING`: the string is a PowerShell script. One computed
/// at run time, or fetched from the network, cannot be read.
fn invoke_expression(args: &[Token]) -> Inner<'_> {
    if args.is_empty() {
        return Inner::Nothing;
    }
    let source = joined(args);
    let lower = source.to_ascii_lowercase();
    let fetches = DOWNLOADS.iter().any(|marker| lower.contains(marker))
        || DOWNLOAD_ALIASES.iter().any(|alias| has_word(&lower, alias));
    if source.contains('$') || fetches {
        return Inner::Unknown(
            "`Invoke-Expression` runs a string computed or downloaded at run time, which cannot \
             be checked before it runs"
                .to_string(),
        );
    }
    script(source)
}

/// `Start-Process FILE -ArgumentList ARGS`: a command line of `cmd`'s kind.
fn start_process(args: &[Token]) -> Inner<'_> {
    const VALUES: &[&str] = &[
        "verb",
        "workingdirectory",
        "windowstyle",
        "credential",
        "environment",
        "redirectstandardinput",
        "redirectstandardoutput",
        "redirectstandarderror",
    ];
    let mut file: Option<&str> = None;
    let mut arguments = String::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        let Some(body) = text.strip_prefix('-').filter(|b| !b.is_empty()) else {
            file.get_or_insert(text);
            continue;
        };
        let (name, attached) = match body.split_once(':') {
            Some((name, value)) => (name.to_ascii_lowercase(), Some(value)),
            None => (body.to_ascii_lowercase(), None),
        };
        let mut take = || attached.or_else(|| words.next().map(|t| t.text.as_str()));
        if name.len() >= 2 && "filepath".starts_with(name.as_str()) {
            file = take().or(file);
        } else if name.len() >= 2 && "argumentlist".starts_with(name.as_str()) || name == "args" {
            arguments = take().unwrap_or_default().replace(',', " ");
        } else if name.len() >= 2 && VALUES.iter().any(|full| full.starts_with(name.as_str())) {
            take();
        }
    }
    let Some(file) = file else {
        return Inner::Nothing;
    };
    let file = if file.contains(char::is_whitespace) {
        format!("\"{file}\"")
    } else {
        file.to_string()
    };
    Inner::Payloads(vec![Payload::windows(
        Dialect::Cmd,
        format!("{file} {arguments}"),
    )])
}

/// PowerShell's `-EncodedCommand`: base64 of UTF-16LE text.
pub(crate) fn decode_utf16le_base64(text: &str) -> Option<String> {
    let bytes = base64_decode(text)?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .iter()
        .step_by(2)
        .zip(bytes.iter().skip(1).step_by(2))
        .map(|(low, high)| u16::from_le_bytes([*low, *high]))
        .collect();
    String::from_utf16(&units).ok()
}

/// Standard base64 (RFC 4648), ignoring whitespace and padding. `None` on any
/// other character or a truncated group.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    }
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut digits = 0usize;
    for c in text.bytes() {
        if c.is_ascii_whitespace() || c == b'=' {
            continue;
        }
        buffer = (buffer << 6) | value(c)?;
        bits += 6;
        digits += 1;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    // A lone trailing digit carries fewer than 8 bits: not a valid encoding.
    (digits % 4 != 1).then_some(out)
}
