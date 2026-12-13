//! Clipboard support: OSC 52 sequence generation and fallback to system clipboard via `arboard`.

use std::io::Write;

use pled_harness_i18n::t;

pub use crate::clipboard_read::*;

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod clipboard_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Osc52,
    System,
    Both,
}

#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("stdout write failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("system clipboard failed: {0}")]
    System(String),
    #[error("all clipboard methods failed")]
    AllFailed,
}

/// Localized remote clipboard hint shown in the OSC 52 warning toast.
pub fn remote_hint_text() -> String {
    t!("tui-clipboard-remote-hint")
}

/// Encodes raw bytes as a standard base64 string.
pub fn base64_encode(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (chunks, remainder) = bytes.as_chunks::<3>();

    for chunk in chunks {
        let b0 = chunk[0] as usize;
        let b1 = chunk[1] as usize;
        let b2 = chunk[2] as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARSET[(n >> 18) & 63] as char);
        out.push(CHARSET[(n >> 12) & 63] as char);
        out.push(CHARSET[(n >> 6) & 63] as char);
        out.push(CHARSET[n & 63] as char);
    }

    match remainder.len() {
        1 => {
            let n = (remainder[0] as usize) << 16;
            out.push(CHARSET[(n >> 18) & 63] as char);
            out.push(CHARSET[(n >> 12) & 63] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((remainder[0] as usize) << 16) | ((remainder[1] as usize) << 8);
            out.push(CHARSET[(n >> 18) & 63] as char);
            out.push(CHARSET[(n >> 12) & 63] as char);
            out.push(CHARSET[(n >> 6) & 63] as char);
            out.push('=');
        }
        _ => {}
    }

    out
}

/// Formats the OSC 52 sequence for text, wrapping in tmux DCS passthrough when inside tmux.
pub fn osc52_sequence(text: &str, in_tmux: bool) -> Vec<u8> {
    let b64 = base64_encode(text.as_bytes());
    let seq = format!("\x1b]52;c;{b64}\x07");
    if in_tmux {
        format!("\x1bPtmux;\x1b{seq}\x1b\\").into_bytes()
    } else {
        seq.into_bytes()
    }
}

/// Whether the clipboard is remote (tmux or an SSH connection): the only thing
/// the OSC 52 warning needs to know.
pub fn is_remote_clipboard() -> bool {
    ["TMUX", "SSH_TTY", "SSH_CONNECTION"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|v| !v.trim().is_empty()))
}

/// Copies text: first writes OSC 52 to stdout; then also attempts system clipboard via `arboard`.
pub fn copy(text: &str) -> Result<Method, ClipboardError> {
    let in_tmux = std::env::var_os("TMUX").is_some();
    let seq = osc52_sequence(text, in_tmux);

    let osc52_result = (|| -> std::io::Result<()> {
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(&seq)?;
        stdout.flush()?;
        Ok(())
    })();
    let osc52_ok = osc52_result.is_ok();

    let arboard_result = (|| -> Result<(), String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        clipboard.set_text(text).map_err(|e| e.to_string())?;
        Ok(())
    })();
    let arboard_ok = arboard_result.is_ok();

    match (osc52_ok, arboard_ok) {
        (true, true) => Ok(Method::Both),
        (true, false) => Ok(Method::Osc52),
        (false, true) => Ok(Method::System),
        (false, false) => {
            log::warn!(
                "clipboard copy failed: OSC 52 err={:?}, system arboard err={:?}",
                osc52_result.as_ref().err(),
                arboard_result.as_ref().err(),
            );
            if let Err(e) = osc52_result {
                Err(ClipboardError::Io(e))
            } else if let Err(e) = arboard_result {
                Err(ClipboardError::System(e))
            } else {
                Err(ClipboardError::AllFailed)
            }
        }
    }
}
