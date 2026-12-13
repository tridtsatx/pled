//! Pure view-model logic for [`PermissionCard`](super::PermissionCard) and
//! [`QuestionCard`](super::QuestionCard), kept independent of GPUI rendering so
//! it can be exhaustively unit-tested.

use pled_harness_types::{
    FREE_TEXT_MAX_CHARS, PermissionDecision, PermissionRequest, Question, QuestionAnswer,
    REASON_MAX_CHARS, RiskLevel,
};

use pled_harness_i18n::t;

use crate::widgets::diff_model::parse_unified_hunks;

/// Visual and behavioral risk bucket derived from [`RiskLevel`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskTone {
    Safe,
    Caution,
    Dangerous,
}

/// Maps a wire [`PermissionRequest::risk`] value into a UI [`RiskTone`].
///
/// Requests with `risk: None` (such as file edits in Build mode) default to
/// [`RiskTone::Caution`] so they remain highlighted for review without blocking
/// normal approval shortcuts.
pub fn risk_tone_for_request(risk: Option<RiskLevel>) -> RiskTone {
    match risk {
        Some(RiskLevel::Safe | RiskLevel::Low) => RiskTone::Safe,
        Some(RiskLevel::Confirm) | None => RiskTone::Caution,
        Some(RiskLevel::Catastrophic) => RiskTone::Dangerous,
    }
}

/// Human-readable label for the risk badge chip.
pub fn risk_chip_label(risk: Option<RiskLevel>) -> String {
    match risk {
        Some(RiskLevel::Safe) => t!("overlay-prompts-risk-safe"),
        Some(RiskLevel::Low) => t!("overlay-prompts-risk-low"),
        Some(RiskLevel::Confirm) => t!("overlay-prompts-risk-caution"),
        Some(RiskLevel::Catastrophic) => t!("overlay-prompts-risk-dangerous"),
        None => t!("overlay-prompts-risk-caution"),
    }
}

/// Returns the default decision executed by pressing `Enter` on a permission card.
pub fn default_permission_decision(tone: RiskTone) -> PermissionDecision {
    match tone {
        RiskTone::Safe | RiskTone::Caution => PermissionDecision::AllowOnce,
        RiskTone::Dangerous => PermissionDecision::Deny,
    }
}

/// Returns `true` when `tool` represents a file edit/write request.
pub fn is_edit_tool(tool: &str) -> bool {
    matches!(
        tool.trim().to_ascii_lowercase().as_str(),
        "edit" | "multi_edit" | "write"
    )
}

/// Extracts a clean file path or subject from an edit/write permission title.
pub fn extract_edit_path(request: &PermissionRequest) -> String {
    let trimmed = request.title.trim();
    let without_prefix = trimmed
        .strip_prefix("Edit: ")
        .or_else(|| trimmed.strip_prefix("Edit "))
        .or_else(|| trimmed.strip_prefix("Write: "))
        .or_else(|| trimmed.strip_prefix("Write "))
        .unwrap_or(trimmed);
    without_prefix
        .strip_suffix(" (outside workspace)")
        .unwrap_or(without_prefix)
        .trim()
        .to_string()
}

/// Parsed body content of a [`PermissionRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionBody {
    /// File edit/write carrying a unified diff patch.
    Edit { path: String, patch: String },
    /// Command or generic tool call with optional risk classifier summary.
    Command {
        command: String,
        risk_summary: Option<String>,
    },
}

/// Parses [`PermissionRequest::detail`] into either an edit diff or a command + risk summary.
pub fn parse_permission_body(request: &PermissionRequest) -> PermissionBody {
    if is_edit_tool(&request.tool) && !parse_unified_hunks(&request.detail).is_empty() {
        return PermissionBody::Edit {
            path: extract_edit_path(request),
            patch: request.detail.clone(),
        };
    }

    if let Some((command, summary)) = request.detail.split_once("\n\nRisk: ") {
        let summary = summary.trim();
        return PermissionBody::Command {
            command: command.to_string(),
            risk_summary: (!summary.is_empty()).then(|| summary.to_string()),
        };
    }

    PermissionBody::Command {
        command: request.detail.clone(),
        risk_summary: None,
    }
}

/// Descriptor for one decision button rendered on [`PermissionCard`](super::PermissionCard).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionOptionSpec {
    pub decision: PermissionDecision,
    pub label: String,
    pub key_digit: u8,
    pub shortcut_hint: Option<&'static str>,
    pub is_default: bool,
}

/// Builds the ordered list of decision options for `request`.
///
/// Dangerous requests put `Deny` first as the default action and omit session
/// and project remember scopes. Project scope is only offered when
/// `request.project_rule` is present.
pub fn permission_options(request: &PermissionRequest) -> Vec<PermissionOptionSpec> {
    let tone = risk_tone_for_request(request.risk);
    let edit = is_edit_tool(&request.tool);

    if tone == RiskTone::Dangerous {
        return vec![
            PermissionOptionSpec {
                decision: PermissionDecision::Deny,
                label: if edit {
                    t!("overlay-permission-option-reject")
                } else {
                    t!("overlay-permission-option-deny")
                },
                key_digit: 1,
                shortcut_hint: Some("Enter"),
                is_default: true,
            },
            PermissionOptionSpec {
                decision: PermissionDecision::AllowOnce,
                label: if edit {
                    t!("overlay-permission-option-apply-anyway")
                } else {
                    t!("overlay-permission-option-allow-once")
                },
                key_digit: 2,
                shortcut_hint: None,
                is_default: false,
            },
        ];
    }

    let mut options = vec![
        PermissionOptionSpec {
            decision: PermissionDecision::AllowOnce,
            label: if edit {
                t!("overlay-permission-option-apply")
            } else {
                t!("overlay-permission-option-allow-once")
            },
            key_digit: 1,
            shortcut_hint: Some("Enter"),
            is_default: true,
        },
        PermissionOptionSpec {
            decision: PermissionDecision::AllowSession,
            label: if edit {
                t!("overlay-permission-option-apply-session")
            } else {
                t!("overlay-permission-option-allow-session")
            },
            key_digit: 2,
            shortcut_hint: Some("A"),
            is_default: false,
        },
    ];

    let mut next_digit = 3_u8;
    if let Some(rule) = request
        .project_rule
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        options.push(PermissionOptionSpec {
            decision: PermissionDecision::AllowProject,
            label: t!("overlay-permission-option-allow-project", rule = rule),
            key_digit: next_digit,
            shortcut_hint: None,
            is_default: false,
        });
        next_digit += 1;
    }

    options.push(PermissionOptionSpec {
        decision: PermissionDecision::Deny,
        label: if edit {
            t!("overlay-permission-option-reject")
        } else {
            t!("overlay-permission-option-deny")
        },
        key_digit: next_digit,
        shortcut_hint: Some("Esc"),
        is_default: false,
    });

    options
}

/// Action mapped from a keydown event on [`PermissionCard`](super::PermissionCard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionKeyAction {
    Decide(PermissionDecision),
    OpenNote,
    Explain,
    None,
}

/// Maps a key press (when the inline note input is closed) to a [`PermissionKeyAction`].
pub fn map_permission_key(
    key: &str,
    key_char: Option<&str>,
    shift: bool,
    ctrl_or_alt_or_cmd: bool,
    options: &[PermissionOptionSpec],
) -> PermissionKeyAction {
    if ctrl_or_alt_or_cmd {
        return PermissionKeyAction::None;
    }

    let normalized = key.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "enter" if !shift => {
            let decision = options
                .iter()
                .find(|opt| opt.is_default)
                .map(|opt| opt.decision)
                .unwrap_or(PermissionDecision::Deny);
            return PermissionKeyAction::Decide(decision);
        }
        "escape" => return PermissionKeyAction::Decide(PermissionDecision::Deny),
        "a" => {
            if options
                .iter()
                .any(|opt| opt.decision == PermissionDecision::AllowSession)
            {
                return PermissionKeyAction::Decide(PermissionDecision::AllowSession);
            }
            return PermissionKeyAction::None;
        }
        "e" => return PermissionKeyAction::Explain,
        "n" => return PermissionKeyAction::OpenNote,
        _ => {}
    }

    if let Some(digit) = parse_digit_1_to_9(&normalized, key_char)
        && let Some(opt) = options.iter().find(|opt| opt.key_digit == digit)
    {
        return PermissionKeyAction::Decide(opt.decision);
    }

    PermissionKeyAction::None
}

/// Caps a permission deny note to [`REASON_MAX_CHARS`] and returns `None` when blank.
pub fn cap_deny_reason(raw: &str) -> Option<String> {
    cap_trimmed(raw, REASON_MAX_CHARS)
}

/// Detached explanation state displayed inside [`PermissionCard`](super::PermissionCard).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ExplainState {
    #[default]
    Idle,
    Requested,
    Done {
        text: String,
        level: Option<pled_harness_types::ExplainLevel>,
    },
}

/// In-progress draft state for one question inside [`QuestionCard`](super::QuestionCard).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuestionDraft {
    pub selected: Vec<usize>,
    pub using_free_text: bool,
    pub free_text: String,
    pub skipped: bool,
    pub focused_row: usize,
}

impl QuestionDraft {
    /// Initializes a draft from `question`, pre-selecting the recommended option
    /// for single-select questions and focusing it when present.
    pub fn for_question(question: &Question) -> Self {
        let recommended = question.recommended_index();
        let selected = if !question.multi_select {
            recommended.into_iter().collect()
        } else {
            Vec::new()
        };
        Self {
            selected,
            using_free_text: false,
            free_text: String::new(),
            skipped: false,
            focused_row: recommended.unwrap_or(0),
        }
    }
}

/// Action mapped from a keydown event on [`QuestionCard`](super::QuestionCard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionKeyAction {
    SelectOption(usize),
    ActivateFreeText,
    MoveFocus(isize),
    ToggleFocused,
    SubmitOrNext,
    Cancel,
    None,
}

/// Maps a key press (when the free-text input is unfocused) to a [`QuestionKeyAction`].
pub fn map_question_key(
    key: &str,
    key_char: Option<&str>,
    ctrl_or_alt_or_cmd: bool,
    option_count: usize,
    multi_select: bool,
) -> QuestionKeyAction {
    if ctrl_or_alt_or_cmd {
        return QuestionKeyAction::None;
    }

    let normalized = key.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "escape" => return QuestionKeyAction::Cancel,
        "enter" => return QuestionKeyAction::SubmitOrNext,
        "up" => return QuestionKeyAction::MoveFocus(-1),
        "down" => return QuestionKeyAction::MoveFocus(1),
        "space" if multi_select => return QuestionKeyAction::ToggleFocused,
        _ => {}
    }

    if let Some(digit) = parse_digit_1_to_9(&normalized, key_char) {
        let index = usize::from(digit - 1);
        if index < option_count {
            return QuestionKeyAction::SelectOption(index);
        }
        if index == option_count {
            return QuestionKeyAction::ActivateFreeText;
        }
    }

    QuestionKeyAction::None
}

/// Applies picking option `index` to `draft` for either single-select or multi-select.
pub fn apply_option_pick(
    draft: &mut QuestionDraft,
    index: usize,
    option_count: usize,
    multi_select: bool,
) {
    if index >= option_count {
        return;
    }
    draft.skipped = false;
    draft.focused_row = index;
    if multi_select {
        if let Some(pos) = draft
            .selected
            .iter()
            .position(|&existing| existing == index)
        {
            draft.selected.remove(pos);
        } else {
            draft.selected.push(index);
        }
    } else {
        draft.using_free_text = false;
        draft.selected.clear();
        draft.selected.push(index);
    }
}

/// Caps free-text input to [`FREE_TEXT_MAX_CHARS`] and returns `None` when blank.
pub fn cap_free_text(raw: &str) -> Option<String> {
    cap_trimmed(raw, FREE_TEXT_MAX_CHARS)
}

/// Returns `true` when `draft` has enough information to advance or submit.
pub fn can_submit_question_step(
    draft: &QuestionDraft,
    option_count: usize,
    multi_select: bool,
) -> bool {
    if draft.skipped {
        return true;
    }
    let has_valid_selection = draft.selected.iter().any(|&i| i < option_count);
    let has_free_text = !draft.free_text.trim().is_empty();
    if multi_select {
        has_valid_selection || has_free_text
    } else if draft.using_free_text {
        has_free_text
    } else {
        has_valid_selection
    }
}

/// Assembles a protocol [`QuestionAnswer`] from `draft`.
pub fn assemble_question_answer(
    draft: &QuestionDraft,
    option_count: usize,
    multi_select: bool,
) -> QuestionAnswer {
    if draft.skipped {
        return QuestionAnswer::cancelled();
    }

    let mut selected = Vec::new();
    for &idx in &draft.selected {
        if idx < option_count && !selected.contains(&idx) {
            selected.push(idx);
        }
    }
    let free_text = cap_free_text(&draft.free_text);

    if multi_select {
        return QuestionAnswer {
            selected,
            free_text,
            cancelled: false,
        };
    }

    if draft.using_free_text {
        return QuestionAnswer {
            selected: Vec::new(),
            free_text,
            cancelled: false,
        };
    }

    if let Some(&first) = selected.first() {
        return QuestionAnswer {
            selected: vec![first],
            free_text: None,
            cancelled: false,
        };
    }

    if let Some(text) = free_text {
        return QuestionAnswer {
            selected: Vec::new(),
            free_text: Some(text),
            cancelled: false,
        };
    }

    QuestionAnswer::cancelled()
}

fn parse_digit_1_to_9(normalized_key: &str, key_char: Option<&str>) -> Option<u8> {
    let candidate = if normalized_key.len() == 1 {
        normalized_key.chars().next()
    } else {
        key_char
            .and_then(|s| s.chars().next())
            .filter(|_| key_char.is_some_and(|s| s.chars().count() == 1))
    }?;
    if ('1'..='9').contains(&candidate) {
        Some((candidate as u8) - b'0')
    } else {
        None
    }
}

fn cap_trimmed(raw: &str, max_chars: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= max_chars {
        return Some(trimmed.to_string());
    }
    let capped: String = trimmed.chars().take(max_chars).collect();
    let capped_trimmed = capped.trim();
    if capped_trimmed.is_empty() {
        None
    } else {
        Some(capped_trimmed.to_string())
    }
}

#[cfg(test)]
#[path = "logic_tests.rs"]
mod logic_tests;
