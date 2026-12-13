//! The marker line a foreground `bash` result carries when its own timeout
//! killed the command. The tool writes it (model-facing content and the row
//! preview alike), the clients read it back to draw a "timed out" chip in
//! place of `exit N`; both sides share this one definition.

const PREFIX: &str = "[timed out after ";

/// `[timed out after 30s, killed]`, the line that ends a timed-out result.
pub fn timed_out_line(secs: u64) -> String {
    format!("{PREFIX}{secs}s, killed]")
}

fn is_timed_out_line(line: &str) -> bool {
    let line = line.trim();
    line.starts_with(PREFIX) && line.ends_with(']')
}

/// Whether `output` carries the marker, and `output` without that line (so a
/// client shows the chip instead of the raw marker). Allocates only when the
/// marker is there.
pub fn split_timed_out(output: &str) -> (bool, std::borrow::Cow<'_, str>) {
    if !output.lines().any(is_timed_out_line) {
        return (false, std::borrow::Cow::Borrowed(output));
    }
    let kept: Vec<&str> = output
        .lines()
        .filter(|line| !is_timed_out_line(line))
        .collect();
    (true, std::borrow::Cow::Owned(kept.join("\n")))
}

#[cfg(test)]
#[path = "bash_marker_tests.rs"]
mod bash_marker_tests;
