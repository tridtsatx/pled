//! Binding representation, parsing, canonical formatting and key-event matching.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A combination of key code and modifier keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BindingError {
    #[error("empty binding specification")]
    Empty,
    #[error("unknown modifier '{0}'")]
    UnknownModifier(String),
    #[error("unknown key '{0}'")]
    UnknownKey(String),
    #[error("missing key in binding specification")]
    MissingKey,
}

/// Parse a binding specification string, e.g. "alt+f", "ctrl+shift+k", "pgup", "enter", "esc", "f5", "space", "a".
pub fn parse_binding(spec: &str) -> Result<Binding, BindingError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(BindingError::Empty);
    }

    let (mod_parts, key_str) = if trimmed == "+" {
        (Vec::new(), "+")
    } else if let Some(prefix) = trimmed.strip_suffix("++") {
        let parts = prefix.split('+').collect::<Vec<_>>();
        (parts, "+")
    } else {
        let parts: Vec<&str> = trimmed.split('+').collect();
        if parts.len() == 1 {
            (Vec::new(), parts[0])
        } else {
            let key = parts[parts.len() - 1];
            let mods = parts[..parts.len() - 1].to_vec();
            (mods, key)
        }
    };

    let mut mods = KeyModifiers::NONE;
    for m in mod_parts {
        let m_clean = m.trim().to_ascii_lowercase();
        if m_clean.is_empty() {
            return Err(BindingError::MissingKey);
        }
        match m_clean.as_str() {
            "ctrl" | "control" => mods.insert(KeyModifiers::CONTROL),
            "alt" => mods.insert(KeyModifiers::ALT),
            "shift" => mods.insert(KeyModifiers::SHIFT),
            "super" | "meta" | "cmd" => mods.insert(KeyModifiers::SUPER),
            other => return Err(BindingError::UnknownModifier(other.to_string())),
        }
    }

    let key_clean = key_str.trim();
    if key_clean.is_empty() {
        return Err(BindingError::MissingKey);
    }

    let key_lower = key_clean.to_ascii_lowercase();
    let code = match key_lower.as_str() {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "backspace" => KeyCode::Backspace,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "space" => KeyCode::Char(' '),
        "delete" | "del" => KeyCode::Delete,
        "insert" | "ins" => KeyCode::Insert,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "pageup" | "pgup" | "page_up" => KeyCode::PageUp,
        "pagedown" | "pgdn" | "page_down" => KeyCode::PageDown,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "+" => KeyCode::Char('+'),
        other => {
            if other.starts_with('f')
                && let Ok(num) = other[1..].parse::<u8>()
                && (1..=24).contains(&num)
            {
                KeyCode::F(num)
            } else if key_clean.chars().count() == 1 {
                let c = key_clean.chars().next().unwrap_or(' ');
                if c.is_ascii_uppercase() {
                    mods.insert(KeyModifiers::SHIFT);
                    KeyCode::Char(c.to_ascii_lowercase())
                } else {
                    KeyCode::Char(c)
                }
            } else {
                return Err(BindingError::UnknownKey(key_clean.to_string()));
            }
        }
    };

    Ok(Binding { code, mods })
}

/// Format a binding into a canonical string that round-trips with `parse_binding`.
pub fn format_binding(b: &Binding) -> String {
    let mut parts = Vec::new();
    if b.mods.contains(KeyModifiers::CONTROL) {
        parts.push("ctrl");
    }
    if b.mods.contains(KeyModifiers::ALT) {
        parts.push("alt");
    }
    if b.mods.contains(KeyModifiers::SHIFT) {
        parts.push("shift");
    }
    if b.mods.contains(KeyModifiers::SUPER) {
        parts.push("super");
    }

    let key_str = match b.code {
        KeyCode::Enter => "enter".to_string(),
        KeyCode::Esc => "esc".to_string(),
        KeyCode::Backspace => "backspace".to_string(),
        KeyCode::Tab => "tab".to_string(),
        KeyCode::BackTab => "backtab".to_string(),
        KeyCode::Delete => "delete".to_string(),
        KeyCode::Insert => "insert".to_string(),
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".to_string(),
        KeyCode::Up => "up".to_string(),
        KeyCode::Down => "down".to_string(),
        KeyCode::PageUp => "pgup".to_string(),
        KeyCode::PageDown => "pgdn".to_string(),
        KeyCode::Home => "home".to_string(),
        KeyCode::End => "end".to_string(),
        KeyCode::F(n) => format!("f{n}"),
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => format!("{c}"),
        _ => "unknown".to_string(),
    };

    parts.push(&key_str);
    parts.join("+")
}

/// Check if a `Binding` matches an incoming crossterm `KeyEvent`.
pub fn matches_key(binding: &Binding, key: KeyEvent) -> bool {
    let mask =
        KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::SUPER;
    let b_mods = binding.mods & mask;
    let k_mods = key.modifiers & mask;

    // Shift+Tab and BackTab compatibility across terminals: the same key arrives
    // as BackTab (any modifiers) or as Tab+SHIFT, so both forms are one family.
    let b_is_backtab = binding.code == KeyCode::BackTab
        || (binding.code == KeyCode::Tab && b_mods.contains(KeyModifiers::SHIFT));
    let k_is_backtab = key.code == KeyCode::BackTab
        || (key.code == KeyCode::Tab && k_mods.contains(KeyModifiers::SHIFT));
    if b_is_backtab && k_is_backtab {
        // SHIFT is not compared: terminals report BackTab with or without it.
        // CONTROL/ALT/SUPER still must match the binding exactly.
        let no_shift = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
        return (b_mods & no_shift) == (k_mods & no_shift);
    }

    match (binding.code, key.code) {
        (KeyCode::Char(bc), KeyCode::Char(kc)) => {
            if !bc.eq_ignore_ascii_case(&kc) {
                return false;
            }
            let b_shift = b_mods.contains(KeyModifiers::SHIFT);
            let k_shift = k_mods.contains(KeyModifiers::SHIFT) || kc.is_ascii_uppercase();
            if b_shift != k_shift {
                return false;
            }
            let no_shift = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
            (b_mods & no_shift) == (k_mods & no_shift)
        }
        (b_code, k_code) if b_code == k_code => b_mods == k_mods,
        _ => false,
    }
}
