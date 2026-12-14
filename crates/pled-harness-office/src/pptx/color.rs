//! Color and font normalization plus XML escaping for DrawingML.
//!
//! Ported from plexify `apps/converter/src/pptx/color.rs`.

fn named_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "purple" => "800080",
        "gray" | "grey" => "808080",
        "silver" => "c0c0c0",
        "maroon" => "800000",
        "navy" => "000080",
        "teal" => "008080",
        "olive" => "808000",
        "lime" => "00ff00",
        "aqua" | "cyan" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        _ => return None,
    })
}

pub fn no_hash(c: &str) -> String {
    c.trim().trim_start_matches('#').to_ascii_lowercase()
}

pub fn upper_hex(c: &str) -> String {
    c.to_ascii_uppercase()
}

pub fn normalize_color(c: &str, fallback: &str) -> String {
    hex_or_name(c).unwrap_or_else(|| fallback.to_string())
}

fn hex_or_name(c: &str) -> Option<String> {
    let h = no_hash(c);
    if let Some(v) = named_color(&h) {
        return Some(v.to_string());
    }
    let h: String = if h.len() == 3 {
        h.chars().flat_map(|ch| [ch, ch]).collect()
    } else {
        h
    };
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

pub fn sanitize_font(f: &str, fallback: &str) -> String {
    let cleaned: String = f
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | ' ' | '-' | '.'))
        .collect();
    let clean: String = cleaned.trim().chars().take(64).collect();
    if clean.is_empty() {
        fallback.to_string()
    } else {
        clean
    }
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32)) => {}
            c => out.push(c),
        }
    }
    out
}
