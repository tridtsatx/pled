//! What the session is actually doing right now, and how that is worded, coloured
//! and clocked on the activity line (spec §3).
//!
//! Everything here is a pure function of state plus elapsed milliseconds: the draw
//! path must never read the clock itself, or the displayed duration jumps around
//! between redraws instead of ticking once per second.

use pled_harness_i18n::t;
use pled_harness_render::Glyphs;

#[cfg(test)]
#[path = "activity_tests.rs"]
mod activity_tests;

/// Animation frames per trailing-dot step, tuned for the 66 ms animation
/// tick: `thinking.` → `thinking..` → `thinking...` lands every ~460 ms,
/// which reads as a calm progress marker instead of a 15 fps strobe.
pub const DOT_DIVIDER: u64 = 7;

/// What the session is doing. The activity line renders exactly one of these,
/// and only while the main agent's own turn is running — background agents and
/// tasks keep their rail entries and card animations, but waiting on them is
/// plain idle on this line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The model is reasoning: no tool running, nothing streaming yet.
    Thinking,
    /// The model is producing its answer.
    Responding,
    /// A tool call is executing; the string is the tool's title.
    Tool(String),
    /// The model request waits on the provider before it streams (retry
    /// backoff, a full account queue).
    Waiting(crate::state::wait::PendingWait),
}

impl Phase {
    /// The phase in words: `Thinking…` leads the Claude-Code thinking line,
    /// the others follow the activity bar. `elapsed_ms` is the phase's age,
    /// which a provider wait counts down from.
    pub fn label(&self, elapsed_ms: u64, glyphs: &Glyphs) -> String {
        match self {
            Self::Thinking => {
                if glyphs.ascii {
                    t!("app-activity-thinking-ascii")
                } else {
                    t!("app-activity-thinking")
                }
            }
            Self::Responding => {
                if glyphs.ascii {
                    t!("app-activity-responding-ascii")
                } else {
                    t!("app-activity-responding")
                }
            }
            Self::Tool(title) => title.clone(),
            Self::Waiting(wait) => wait.label(elapsed_ms),
        }
    }
}

/// Trailing dots for an in-progress label: `".  "`, `".. "`, `"..."` picked
/// by `(frame / DOT_DIVIDER) % 3` — always 3 display cells wide so everything
/// to the right of the label stays put between frames (§9.2). `…` is never
/// used in the animation: it is one cell wide and would shrink the suffix.
pub fn trailing_dots(frame: u64, _glyphs: &Glyphs) -> &'static str {
    match (frame / DOT_DIVIDER) % 3 {
        0 => ".  ",
        1 => ".. ",
        _ => "...",
    }
}

/// The thinking glyph's cycle (Claude Code's star): one shape at a time, never
/// a colour change, stepping on the dots' calm divider (~460 ms a shape).
const THINKING_GLYPHS: [&str; 8] = ["✻", "✽", "✻", "✶", "✳", "✢", "✳", "✶"];

/// The star a reasoning block in the transcript keeps (`mockThink`): the
/// cycle's resting shape, so a cached row never needs a frame.
pub fn thinking_still(glyphs: &Glyphs) -> &'static str {
    if glyphs.ascii { "*" } else { "✻" }
}

/// The glyph leading `Thinking…` on `frame`; ASCII has a single `*`.
pub fn thinking_glyph(frame: u64, glyphs: &Glyphs) -> &'static str {
    if glyphs.ascii {
        return "*";
    }
    THINKING_GLYPHS[((frame / DOT_DIVIDER) % THINKING_GLYPHS.len() as u64) as usize]
}

/// `14s · ↓ 1.2k tokens` — the thinking line's parenthetical. `secs` is
/// `None` when the span is not known (a reasoning block nothing followed);
/// a zero token count says nothing and is left out.
pub fn thinking_meta(secs: Option<&str>, tokens: u64, glyphs: &Glyphs) -> String {
    let tokens = (tokens > 0).then(|| {
        t!(
            "app-activity-thinking-tokens",
            arrow = glyphs.arrow_down,
            tokens = pled_harness_types::time::format_tokens(tokens)
        )
    });
    [secs.map(str::to_string), tokens]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(glyphs.dot_sep)
}

/// Whole seconds to display for a phase of age `elapsed_ms`.
///
/// Flooring is what makes the reading stable: a redraw triggered between ticks
/// renders the same number as the tick before it.
pub fn displayed_secs(elapsed_ms: u64) -> u64 {
    elapsed_ms / 1000
}

/// Duration text for the activity line: whole seconds up to a minute, then the
/// shared `m`/`h` formatting. Never sub-second, so the reading cannot flicker.
pub fn format_activity_secs(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        pled_harness_types::time::format_duration_ms(secs * 1000)
    }
}

/// Milliseconds until the displayed second changes, for a phase of age `elapsed_ms`.
///
/// The event loop re-creates its timers on every iteration, so a plain
/// `sleep(1s)` is cancelled and restarted by every animation frame and never
/// fires. Sleeping only to the next boundary of this clock makes the tick
/// survive that: whatever cancels it, the next arming still lands on the boundary.
pub fn ms_to_next_second(elapsed_ms: u64) -> u64 {
    1000 - (elapsed_ms % 1000)
}
