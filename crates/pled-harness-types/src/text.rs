//! Pure text sanitizers shared by the tools (model-facing output) and the GUI.

/// Strips ANSI escape sequences (CSI, OSC, charset shifts, 2-byte ESC) and resolves
/// `\r\n` / progress-bar `\r` overwrites so terminal control codes never leak into UI text.
pub fn strip_ansi(input: &str) -> String {
    let stripped_esc = if input.contains('\u{1b}') {
        strip_escape_sequences(input)
    } else {
        input.to_owned()
    };

    if !stripped_esc.contains('\r') {
        return stripped_esc;
    }

    normalize_carriage_returns(&stripped_esc)
}

fn strip_escape_sequences(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(esc_at) = rest.find('\u{1b}') {
        out.push_str(&rest[..esc_at]);
        let after_esc = &rest[esc_at + 1..];
        let bytes = after_esc.as_bytes();
        if bytes.is_empty() {
            rest = "";
            break;
        }

        let mut skip = match bytes[0] {
            // CSI: ESC [ params... final (0x40..=0x7E)
            b'[' => {
                let mut i = 1;
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if (0x40..=0x7e).contains(&b) {
                        break;
                    }
                }
                i
            }
            // OSC: ESC ] ... (BEL or ST `ESC \`)
            b']' => {
                let mut i = 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                i
            }
            // Charset and other 2-byte ESC sequences
            b'(' | b')' | b'*' | b'+' | b'#' => bytes.len().min(2),
            _ => 1,
        };

        while skip < bytes.len() && !after_esc.is_char_boundary(skip) {
            skip += 1;
        }
        rest = &after_esc[skip..];
    }

    out.push_str(rest);
    out
}

fn normalize_carriage_returns(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut first_line = true;

    for raw_line in input.split('\n') {
        if !first_line {
            out.push('\n');
        }
        first_line = false;

        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !line.contains('\r') {
            out.push_str(line);
            continue;
        }

        // Terminal progress lines rewrite the current row with `\r`: keep the last non-empty slice.
        let resolved = line
            .split('\r')
            .rfind(|part| !part.is_empty())
            .unwrap_or("");
        out.push_str(resolved);
    }

    out
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod text_tests;
