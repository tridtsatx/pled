//! Pure logic for the composer: `/` and `@` trigger detection at the caret,
//! fuzzy command/file filtering and highlight ranges, popup navigation, mode
//! presentation, and event-driven double-Esc stop logic.

use std::ops::Range;
use std::time::{Duration, Instant};

use pled_harness_app::at_complete::AtCandidate;

use super::types::ComposerCommand;

/// Maximum rows displayed in the `/` or `@` completion popover.
pub const MAX_POPUP_ITEMS: usize = 8;

/// Rows a bare `@` shows: the first entries of the session directory, a glance rather than a list.
pub const BARE_MENTION_ROWS: usize = 5;

/// Rows the `@` popup shows for `query`: a few for a bare `@`, the usual cap once the user is
/// narrowing down with a typed path.
pub fn mention_popup_limit(query: &str) -> usize {
    if query.is_empty() {
        BARE_MENTION_ROWS
    } else {
        MAX_POPUP_ITEMS
    }
}

/// Maximum interval between two `Esc` presses while busy to stop the turn (zero timers).
pub const ESC_DOUBLE_PRESS_WINDOW: Duration = Duration::from_secs(2);

/// What Enter does with the draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    /// A message for the model (or a `/command`).
    Prompt,
    /// A leading `!`: a shell command the user runs in the session directory, its output
    /// landing in the transcript (the TUI's bash mode, the same `pled_harness_app::bash` rules).
    Shell,
}

/// The mode a draft is in: `!` at the very start switches to [`InputMode::Shell`], and
/// deleting that `!` (Backspace on a lone `!`) switches back.
pub fn input_mode(text: &str) -> InputMode {
    if pled_harness_app::bash::is_bash_mode(text) {
        InputMode::Shell
    } else {
        InputMode::Prompt
    }
}

/// Whether the draft can be sent: a shell draft needs a command after the `!` (a bare `!`
/// would otherwise go to the model as a message), a prompt needs text or an attachment.
pub fn can_submit(text: &str, has_attachments: bool) -> bool {
    match input_mode(text) {
        InputMode::Shell if !has_attachments => {
            !pled_harness_app::bash::command_text(text).is_empty()
        }
        InputMode::Shell | InputMode::Prompt => !text.trim().is_empty() || has_attachments,
    }
}

/// Which completion popup is active at the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriggerKind {
    Slash,
    Mention,
}

/// Stable identity of an active trigger token (used to keep `Esc` dismissal scoped to one token).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TriggerKey {
    pub kind: TriggerKind,
    pub from: usize,
}

/// Active `/` command or `@` file completion trigger surrounding the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub query: String,
    /// Start byte offset of the leading `/` or `@`.
    pub from: usize,
    /// End byte offset (the caret position).
    pub to: usize,
}

impl Trigger {
    pub fn key(&self) -> TriggerKey {
        TriggerKey {
            kind: self.kind,
            from: self.from,
        }
    }
}

/// Detects a `/` trigger at the start of the buffer or an `@` token ending at `caret`.
pub fn detect_trigger(text: &str, caret: usize) -> Option<Trigger> {
    let caret = clamp_boundary(text, caret);
    let before = &text[..caret];

    // `/` only triggers at byte 0 before any whitespace.
    if let Some(rest) = before.strip_prefix('/')
        && !rest.chars().any(char::is_whitespace)
        && rest
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))
    {
        return Some(Trigger {
            kind: TriggerKind::Slash,
            query: rest.to_owned(),
            from: 0,
            to: caret,
        });
    }

    // `@` triggers at index 0 or immediately after whitespace, with no whitespace/at in query.
    let at_pos = before.rfind('@')?;
    let preceded_ok = at_pos == 0
        || before[..at_pos]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
    if !preceded_ok {
        return None;
    }
    let query = &before[at_pos + 1..];
    if query.chars().any(char::is_whitespace) {
        return None;
    }

    Some(Trigger {
        kind: TriggerKind::Mention,
        query: query.to_owned(),
        from: at_pos,
        to: caret,
    })
}

/// Shared palette matcher (byte ranges in `text`, colour-only highlighting).
pub fn fuzzy_match_highlights(query: &str, text: &str) -> Option<(i32, Vec<Range<usize>>)> {
    crate::overlays::common::fuzzy_match_ranges(query, text)
}

/// Ranked command match for the `/` popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedCommand {
    pub index: usize,
    pub score: i32,
    pub name_highlights: Vec<Range<usize>>,
}

/// Filters and ranks slash commands/skills against `query`, capped to `limit`.
pub fn filter_commands(
    commands: &[ComposerCommand],
    query: &str,
    limit: usize,
) -> Vec<RankedCommand> {
    if limit == 0 {
        return Vec::new();
    }
    if query.is_empty() {
        return commands
            .iter()
            .enumerate()
            .take(limit)
            .map(|(index, _)| RankedCommand {
                index,
                score: 0,
                name_highlights: Vec::new(),
            })
            .collect();
    }

    let mut hits: Vec<RankedCommand> = commands
        .iter()
        .enumerate()
        .filter_map(|(index, cmd)| {
            if let Some((score, highlights)) = fuzzy_match_highlights(query, &cmd.name) {
                Some(RankedCommand {
                    index,
                    score: score + 20,
                    name_highlights: highlights,
                })
            } else {
                let (help_score, _) = fuzzy_match_highlights(query, &cmd.help)?;
                Some(RankedCommand {
                    index,
                    score: help_score,
                    name_highlights: Vec::new(),
                })
            }
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                commands[a.index]
                    .name
                    .len()
                    .cmp(&commands[b.index].name.len())
            })
            .then_with(|| a.index.cmp(&b.index))
    });
    hits.truncate(limit);
    hits
}

/// Ranked file match for the `@` popup, split into basename and parent dir for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedFile {
    pub candidate: AtCandidate,
    pub base_name: String,
    pub parent_dir: String,
    pub base_highlights: Vec<Range<usize>>,
    pub parent_highlights: Vec<Range<usize>>,
    pub score: i32,
}

/// Splits a relative path into `(parent_dir, base_name)` while preserving a directory's trailing `/`.
pub fn split_candidate_path(path: &str) -> (String, String) {
    let is_dir = path.ends_with('/');
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    match trimmed.rsplit_once('/') {
        Some((dir, name)) => (
            dir.to_owned(),
            if is_dir {
                format!("{name}/")
            } else {
                name.to_owned()
            },
        ),
        None => (String::new(), path.to_owned()),
    }
}

/// Filters and ranks a static list of [`AtCandidate`]s against `query` (basename first, then full path).
pub fn rank_file_candidates(
    candidates: &[AtCandidate],
    query: &str,
    limit: usize,
) -> Vec<RankedFile> {
    if limit == 0 {
        return Vec::new();
    }
    if query.is_empty() {
        let mut sorted: Vec<&AtCandidate> = candidates.iter().collect();
        sorted.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.path.cmp(&b.path)));
        return sorted
            .into_iter()
            .take(limit)
            .map(|c| {
                let (parent_dir, base_name) = split_candidate_path(&c.path);
                RankedFile {
                    candidate: c.clone(),
                    base_name,
                    parent_dir,
                    base_highlights: Vec::new(),
                    parent_highlights: Vec::new(),
                    score: 0,
                }
            })
            .collect();
    }

    let mut ranked: Vec<RankedFile> = candidates
        .iter()
        .filter_map(|cand| score_and_highlight_file(cand, query))
        .collect();
    ranked.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.candidate.path.len().cmp(&b.candidate.path.len()))
            .then_with(|| a.candidate.path.cmp(&b.candidate.path))
    });
    ranked.truncate(limit);
    ranked
}

/// Attaches colour-only highlight ranges to already-ranked candidates (from `pled_harness_app::at_complete`).
pub fn highlight_file_candidates(
    candidates: Vec<AtCandidate>,
    query: &str,
    limit: usize,
) -> Vec<RankedFile> {
    candidates
        .into_iter()
        .take(limit)
        .map(|cand| {
            if query.is_empty() {
                let (parent_dir, base_name) = split_candidate_path(&cand.path);
                return RankedFile {
                    candidate: cand,
                    base_name,
                    parent_dir,
                    base_highlights: Vec::new(),
                    parent_highlights: Vec::new(),
                    score: 0,
                };
            }
            score_and_highlight_file(&cand, query).unwrap_or_else(|| {
                let (parent_dir, base_name) = split_candidate_path(&cand.path);
                RankedFile {
                    candidate: cand,
                    base_name,
                    parent_dir,
                    base_highlights: Vec::new(),
                    parent_highlights: Vec::new(),
                    score: 0,
                }
            })
        })
        .collect()
}

fn score_and_highlight_file(cand: &AtCandidate, query: &str) -> Option<RankedFile> {
    let (parent_dir, base_name) = split_candidate_path(&cand.path);
    if let Some((base_score, base_highlights)) = fuzzy_match_highlights(query, &base_name) {
        return Some(RankedFile {
            candidate: cand.clone(),
            base_name,
            parent_dir,
            base_highlights,
            parent_highlights: Vec::new(),
            score: base_score + 15,
        });
    }
    let (full_score, full_ranges) = fuzzy_match_highlights(query, &cand.path)?;
    let (parent_highlights, base_highlights) =
        split_highlights_between_parent_and_base(&parent_dir, &base_name, &full_ranges);
    Some(RankedFile {
        candidate: cand.clone(),
        base_name,
        parent_dir,
        base_highlights,
        parent_highlights,
        score: full_score,
    })
}

fn split_highlights_between_parent_and_base(
    parent_dir: &str,
    base_name: &str,
    full_ranges: &[Range<usize>],
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if parent_dir.is_empty() {
        return (Vec::new(), full_ranges.to_vec());
    }
    let parent_end = parent_dir.len();
    let base_start = parent_end + 1; // skip '/' separator
    let base_end = base_start + base_name.len();

    let mut parent_hl = Vec::new();
    let mut base_hl = Vec::new();
    for r in full_ranges {
        let p_start = r.start.min(parent_end);
        let p_end = r.end.min(parent_end);
        if p_start < p_end {
            parent_hl.push(p_start..p_end);
        }
        let b_start = r.start.max(base_start).min(base_end);
        let b_end = r.end.max(base_start).min(base_end);
        if b_start < b_end {
            base_hl.push((b_start - base_start)..(b_end - base_start));
        }
    }
    (parent_hl, base_hl)
}

/// Wraps popup selection index on Up (`-1`) or Down (`+1`).
pub fn step_popup_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = len as isize;
    (((current as isize + delta) % len_i) + len_i) as usize % len
}

/// What accepting a slash command from the `/` popup does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandAccept {
    /// Submit the command immediately (no-argument command accepted with Enter/click).
    Run(String),
    /// Replace input with `/<name> ` so the user can type arguments.
    Insert(String),
}

/// Decides whether accepting `cmd` runs immediately or inserts `/<name> `.
pub fn command_accept_behavior(cmd: &ComposerCommand, via_tab: bool) -> CommandAccept {
    let name = &cmd.name;
    if via_tab || cmd.is_skill || cmd.usage.trim().contains(char::is_whitespace) {
        CommandAccept::Insert(format!("/{name} "))
    } else {
        CommandAccept::Run(format!("/{name}"))
    }
}

/// Builds the updated `(text, new_caret)` after accepting an `@` candidate.
///
/// Directories keep their trailing `/` without adding a space so the user can immediately
/// continue drilling into files inside the directory; files add a trailing space.
pub fn apply_mention_completion(
    text: &str,
    trigger_from: usize,
    caret: usize,
    candidate: &AtCandidate,
) -> (String, usize) {
    let from = clamp_boundary(text, trigger_from);
    let to = clamp_boundary(text, caret.max(from));
    let path = &candidate.path;
    let inserted = if candidate.is_dir {
        format!("@{path}")
    } else {
        format!("@{path} ")
    };
    let mut next = String::with_capacity(text.len() - (to - from) + inserted.len());
    next.push_str(&text[..from]);
    next.push_str(&inserted);
    next.push_str(&text[to..]);
    (next, from + inserted.len())
}

/// Semantic visual tone for the footer permission-mode chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeTone {
    Build,
    Auto,
    Plan,
    Bypass,
}

/// Maps a permission-mode label to its chip tone.
pub fn mode_tone(label: &str) -> ModeTone {
    match label.trim().to_ascii_lowercase().as_str() {
        "auto" => ModeTone::Auto,
        "plan" => ModeTone::Plan,
        "bypass" => ModeTone::Bypass,
        _ => ModeTone::Build,
    }
}

/// How far the chip leans toward the warning colour. Every mode reads in the same muted
/// neutral; only `Bypass` (permission checks off) keeps a restrained hint of red, because
/// that is the one state worth noticing at a glance.
pub fn mode_warning_tint(tone: ModeTone) -> Option<f32> {
    match tone {
        ModeTone::Bypass => Some(0.35),
        ModeTone::Build | ModeTone::Auto | ModeTone::Plan => None,
    }
}

/// Result of pressing `Esc` in the composer while no popup/lightbox is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscStopDecision {
    Ignored,
    Armed,
    Stop,
}

/// Event-driven double-Esc stop state machine (zero background timers).
pub fn step_esc_stop(
    busy: bool,
    armed_at: Option<Instant>,
    now: Instant,
) -> (EscStopDecision, Option<Instant>) {
    if !busy {
        return (EscStopDecision::Ignored, None);
    }
    if let Some(prev) = armed_at
        && now.saturating_duration_since(prev) <= ESC_DOUBLE_PRESS_WINDOW
    {
        return (EscStopDecision::Stop, None);
    }
    (EscStopDecision::Armed, Some(now))
}

fn clamp_boundary(s: &str, mut index: usize) -> usize {
    index = index.min(s.len());
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}
