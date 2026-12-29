//! GPUI `actions!`, keybinding registration, zero-timer double-Shift / double-Esc gesture
//! detectors, and the canonical shortcut table shared by `ShortcutsSheet` and `SettingsView`.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Modifiers, actions};
use pled_harness_i18n::t;

use crate::composer::{COMPOSER_FILLED_CONTEXT, COMPOSER_KEY_CONTEXT};
use crate::lightbox::LIGHTBOX_KEY_CONTEXT;
use crate::overlays::shortcuts::ShortcutEntry;
use crate::prompts::INLINE_INPUT_KEY_CONTEXT;
use crate::views::FIRST_RUN_KEY_CONTEXT;

/// Key context pushed on the root [`super::Shell`] element.
pub const SHELL_KEY_CONTEXT: &str = "HarnessShell";

/// Section of the shortcut catalog with the application-level keys (standalone only).
/// Maximum interval between two isolated Shift taps to open the command palette.
pub const DOUBLE_SHIFT_WINDOW_MS: u64 = 400;

/// Maximum interval between two `Escape` presses to stop a running turn.
pub const DOUBLE_ESC_WINDOW_MS: u64 = 800;

actions!(
    pled_harness_gui,
    [
        OpenPalette,
        OpenModelPicker,
        OpenSessions,
        NewSession,
        OpenFolder,
        OpenSettings,
        OpenContextView,
        OpenUsage,
        OpenShortcuts,
        ToggleSidebar,
        ToggleRail,
        CycleMode,
        CycleEffort,
        ToggleVoice,
        ToggleLastTool,
        StopOrEscape,
        Quit,
        ClearChat,
        FindInTranscript,
        GoToMessage,
        OpenPromptHistory,
        RetryTurn,
        NextSession,
        PrevSession,
        PrevOwnMessage,
        NextOwnMessage,
        TranscriptTop,
        TranscriptBottom,
        CopyLastReply,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SwitchSlot1,
        SwitchSlot2,
        SwitchSlot3,
        SwitchSlot4,
        SwitchSlot5,
        SwitchSlot6,
        SwitchSlot7,
        SwitchSlot8,
        SwitchSlot9,
    ]
);

/// Builds a binding resolving the `secondary-` alias (Cmd on macOS, Ctrl elsewhere);
/// `KeyBinding::new` cannot do that. Invalid static input is logged and skipped.
fn bind<A: Action>(
    cx: &App,
    keys: &'static str,
    action: A,
    context: Option<&str>,
) -> Option<KeyBinding> {
    let predicate = match context.map(KeyBindingContextPredicate::parse).transpose() {
        Ok(predicate) => predicate.map(Rc::new),
        Err(err) => {
            log::error!("invalid key context for binding {keys}: {err}");
            return None;
        }
    };
    match KeyBinding::load(keys, Box::new(action), predicate, false, None, cx) {
        Ok(binding) => Some(binding),
        Err(err) => {
            log::error!("invalid keybinding {keys}: {err}");
            None
        }
    }
}

/// Which keyboard bindings Pled Harness installs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeymapProfile {
    /// The `pled` desktop app: every binding, including the application-level ones (Ctrl+Q).
    Standalone,
    /// A panel inside a host app: the bindings scoped to Pled Harness's own key contexts only. The host
    /// owns quitting and its windows.
    Embedded,
}

/// What has been bound in this app, so a second panel or window binds nothing twice.
#[derive(Default)]
struct BoundProfiles {
    scoped: bool,
    standalone_only: bool,
}

impl Global for BoundProfiles {}

/// The profile bound in this app: [`KeymapProfile::Standalone`] only when the desktop app bound
/// its application-level keys, [`KeymapProfile::Embedded`] otherwise (including no bindings).
pub fn active_profile(cx: &App) -> KeymapProfile {
    if cx
        .try_global::<BoundProfiles>()
        .is_some_and(|bound| bound.standalone_only)
    {
        KeymapProfile::Standalone
    } else {
        KeymapProfile::Embedded
    }
}

/// The shortcut catalog for what is bound in this app: no Ctrl+Q entry when the host owns quitting.
pub fn shortcuts(cx: &App) -> Vec<ShortcutEntry> {
    let mut entries = default_shortcuts();
    if active_profile(cx) == KeymapProfile::Embedded {
        let app_section = t!("shell-shortcut-section-application");
        entries.retain(|entry| entry.section.as_ref() != app_section);
    }
    entries
}

/// Registers the context-scoped keyboard bindings of `profile`, once per app: calling it again
/// (a second panel, another window) adds nothing. Every binding is scoped to a Pled Harness key
/// context, so none fires while focus is outside Pled Harness's UI.
pub fn register_keybindings(profile: KeymapProfile, cx: &mut App) {
    let bound = cx.default_global::<BoundProfiles>();
    let scoped = !std::mem::replace(&mut bound.scoped, true);
    let standalone_only = profile == KeymapProfile::Standalone
        && !std::mem::replace(&mut bound.standalone_only, true);
    if scoped {
        cx.bind_keys(scoped_bindings(cx));
    }
    if standalone_only {
        cx.bind_keys(bind(cx, "secondary-q", Quit, Some(SHELL_KEY_CONTEXT)));
    }
}

fn scoped_bindings(cx: &App) -> Vec<KeyBinding> {
    let shell_ctx = Some(SHELL_KEY_CONTEXT);
    let non_composer_ctx_str =
        format!("{SHELL_KEY_CONTEXT} && !{COMPOSER_KEY_CONTEXT} && !{FIRST_RUN_KEY_CONTEXT}");
    let non_composer_ctx = Some(non_composer_ctx_str.as_str());
    let non_input_ctx_str = format!(
        "{SHELL_KEY_CONTEXT} && !{INLINE_INPUT_KEY_CONTEXT} && !{COMPOSER_KEY_CONTEXT} && !{LIGHTBOX_KEY_CONTEXT}"
    );
    let non_input_ctx = Some(non_input_ctx_str.as_str());
    let unfilled_ctx_str = format!("{SHELL_KEY_CONTEXT} && !{COMPOSER_FILLED_CONTEXT}");
    let unfilled_ctx = Some(unfilled_ctx_str.as_str());

    let bindings = [
        bind(cx, "secondary-k", OpenPalette, shell_ctx),
        bind(cx, "alt-m", OpenModelPicker, shell_ctx),
        bind(cx, "secondary-n", NewSession, shell_ctx),
        bind(cx, "secondary-p", OpenSessions, shell_ctx),
        bind(cx, "secondary-,", OpenSettings, shell_ctx),
        bind(cx, "secondary-b", ToggleSidebar, shell_ctx),
        bind(cx, "secondary-alt-b", ToggleRail, shell_ctx),
        bind(cx, "secondary-alt-c", OpenContextView, shell_ctx),
        bind(cx, "secondary-/", OpenShortcuts, shell_ctx),
        bind(cx, "?", OpenShortcuts, non_input_ctx),
        bind(cx, "shift-tab", CycleMode, non_composer_ctx),
        bind(cx, "alt-e", CycleEffort, shell_ctx),
        bind(cx, "secondary-o", OpenFolder, shell_ctx),
        bind(cx, "secondary-shift-o", ToggleLastTool, shell_ctx),
        bind(cx, "secondary-l", ClearChat, shell_ctx),
        bind(cx, "secondary-f", FindInTranscript, shell_ctx),
        bind(cx, "secondary-g", GoToMessage, shell_ctx),
        bind(cx, "secondary-shift-r", OpenPromptHistory, shell_ctx),
        bind(cx, "secondary-r", RetryTurn, shell_ctx),
        bind(cx, "secondary-tab", NextSession, shell_ctx),
        bind(cx, "secondary-shift-tab", PrevSession, shell_ctx),
        bind(cx, "alt-up", PrevOwnMessage, shell_ctx),
        bind(cx, "alt-down", NextOwnMessage, shell_ctx),
        // With text in the composer these keys are the editor's (caret, copy).
        bind(cx, "secondary-home", TranscriptTop, unfilled_ctx),
        bind(cx, "secondary-end", TranscriptBottom, unfilled_ctx),
        bind(cx, "secondary-shift-c", CopyLastReply, unfilled_ctx),
        // Pled Harness's own UI zoom (it scales its theme, nothing of the host).
        bind(cx, "secondary-=", ZoomIn, shell_ctx),
        bind(cx, "secondary-shift-=", ZoomIn, shell_ctx),
        bind(cx, "secondary--", ZoomOut, shell_ctx),
        bind(cx, "secondary-0", ZoomReset, shell_ctx),
        bind(cx, "secondary-1", SwitchSlot1, shell_ctx),
        bind(cx, "secondary-2", SwitchSlot2, shell_ctx),
        bind(cx, "secondary-3", SwitchSlot3, shell_ctx),
        bind(cx, "secondary-4", SwitchSlot4, shell_ctx),
        bind(cx, "secondary-5", SwitchSlot5, shell_ctx),
        bind(cx, "secondary-6", SwitchSlot6, shell_ctx),
        bind(cx, "secondary-7", SwitchSlot7, shell_ctx),
        bind(cx, "secondary-8", SwitchSlot8, shell_ctx),
        bind(cx, "secondary-9", SwitchSlot9, shell_ctx),
    ];
    bindings.into_iter().flatten().collect()
}

/// Zero-timer state machine detecting two isolated Shift press-and-release cycles within
/// [`DOUBLE_SHIFT_WINDOW_MS`] milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoubleShiftDetector {
    shift_down: bool,
    tainted: bool,
    last_tap_at: Option<Instant>,
}

impl DoubleShiftDetector {
    /// Call on every `ModifiersChangedEvent`. Returns `true` when the second clean Shift release
    /// completes within `window_ms` milliseconds.
    pub fn on_modifiers_changed(
        &mut self,
        modifiers: Modifiers,
        now: Instant,
        window_ms: u64,
    ) -> bool {
        let other_mods =
            modifiers.control || modifiers.alt || modifiers.platform || modifiers.function;
        if other_mods {
            self.tainted = true;
            self.last_tap_at = None;
            if !modifiers.shift {
                self.shift_down = false;
            }
            return false;
        }

        if modifiers.shift && !self.shift_down {
            // Rising edge of isolated Shift press.
            self.shift_down = true;
            self.tainted = false;
            return false;
        }

        if !modifiers.shift && self.shift_down {
            // Falling edge of Shift release.
            self.shift_down = false;
            if self.tainted {
                self.tainted = false;
                self.last_tap_at = None;
                return false;
            }
            if let Some(prev) = self.last_tap_at
                && now.saturating_duration_since(prev) <= Duration::from_millis(window_ms)
            {
                self.last_tap_at = None;
                return true;
            }
            self.last_tap_at = Some(now);
        }

        false
    }

    /// Cancels any in-flight Shift tap when another key is pressed (e.g. `Shift+Tab` or uppercase).
    pub fn on_other_key(&mut self) {
        self.tainted = true;
        self.last_tap_at = None;
    }
}

/// Result of pressing `Escape` when no modal/drawer/popover is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeOutcome {
    Ignored,
    Armed,
    StopTurn,
}

/// Zero-timer state machine implementing `Esc Esc` to stop a running turn within
/// [`DOUBLE_ESC_WINDOW_MS`] milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoubleEscDetector {
    armed_at: Option<Instant>,
}

impl DoubleEscDetector {
    /// Evaluates an `Escape` press given whether a turn or command is currently running.
    pub fn on_escape(&mut self, turn_active: bool, now: Instant) -> EscapeOutcome {
        if !turn_active {
            self.armed_at = None;
            return EscapeOutcome::Ignored;
        }
        if let Some(prev) = self.armed_at
            && now.saturating_duration_since(prev) <= Duration::from_millis(DOUBLE_ESC_WINDOW_MS)
        {
            self.armed_at = None;
            return EscapeOutcome::StopTurn;
        }
        self.armed_at = Some(now);
        EscapeOutcome::Armed
    }

    pub fn reset(&mut self) {
        self.armed_at = None;
    }
}

/// Canonical keyboard shortcut catalog rendered in [`crate::overlays::shortcuts::ShortcutsSheet`]
/// and [`crate::views::SettingsView`].
pub fn default_shortcuts() -> Vec<ShortcutEntry> {
    let nav = t!("shell-shortcut-section-navigation");
    let model = t!("shell-shortcut-section-model-turn");
    let transcript = t!("shell-shortcut-section-transcript");
    let composer = t!("shell-shortcut-section-composer");
    let app = t!("shell-shortcut-section-application");
    let empty_composer_note = t!("shell-shortcut-note-empty-composer");
    vec![
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-command-palette"),
            ["Ctrl", "K"],
        )
        .alt_chord(["Shift", "Shift"]),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-switch-session"),
            ["Ctrl", "P"],
        ),
        ShortcutEntry::new(nav.clone(), t!("shell-shortcut-new-session"), ["Ctrl", "N"]),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-new-session-folder"),
            ["Ctrl", "O"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-toggle-sidebar"),
            ["Ctrl", "B"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-toggle-rail"),
            ["Ctrl", "Alt", "B"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-context-view"),
            ["Ctrl", "Alt", "C"],
        ),
        ShortcutEntry::new(nav.clone(), t!("shell-shortcut-settings"), ["Ctrl", ","]),
        ShortcutEntry::new(nav.clone(), t!("shell-shortcut-shortcuts"), ["Ctrl", "/"])
            .alt_chord(["?"]),
        ShortcutEntry::new(
            model.clone(),
            t!("shell-shortcut-model-picker"),
            ["Alt", "M"],
        ),
        ShortcutEntry::new(
            model.clone(),
            t!("shell-shortcut-cycle-effort"),
            ["Alt", "E"],
        ),
        ShortcutEntry::new(
            model.clone(),
            t!("shell-shortcut-cycle-mode"),
            ["Shift", "Tab"],
        ),
        ShortcutEntry::new(
            model.clone(),
            t!("shell-shortcut-stop-turn"),
            ["Esc", "Esc"],
        ),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-toggle-last-tool"),
            ["Ctrl", "Shift", "O"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-next-session"),
            ["Ctrl", "Tab"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-prev-session"),
            ["Ctrl", "Shift", "Tab"],
        ),
        ShortcutEntry::new(
            nav.clone(),
            t!("shell-shortcut-session-slot"),
            ["Ctrl", "1…9"],
        )
        .note(t!("shell-shortcut-note-session-slot")),
        ShortcutEntry::new(nav.clone(), t!("shell-shortcut-zoom-in"), ["Ctrl", "="]),
        ShortcutEntry::new(nav.clone(), t!("shell-shortcut-zoom-out"), ["Ctrl", "-"]),
        ShortcutEntry::new(nav, t!("shell-shortcut-zoom-reset"), ["Ctrl", "0"]),
        ShortcutEntry::new(model.clone(), t!("shell-shortcut-retry"), ["Ctrl", "R"])
            .note(t!("shell-shortcut-note-retry")),
        ShortcutEntry::new(model, t!("shell-shortcut-clear-chat"), ["Ctrl", "L"])
            .note(t!("shell-shortcut-note-clear-chat")),
        ShortcutEntry::new(transcript.clone(), t!("shell-shortcut-find"), ["Ctrl", "F"])
            .note(t!("shell-shortcut-note-find")),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-jump-message"),
            ["Ctrl", "G"],
        ),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-prev-own-message"),
            ["Alt", "Up"],
        ),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-next-own-message"),
            ["Alt", "Down"],
        ),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-transcript-top"),
            ["Ctrl", "Home"],
        )
        .note(empty_composer_note.clone()),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-transcript-bottom"),
            ["Ctrl", "End"],
        )
        .note(empty_composer_note),
        ShortcutEntry::new(
            transcript.clone(),
            t!("shell-shortcut-copy-selection"),
            ["Ctrl", "C"],
        ),
        ShortcutEntry::new(
            transcript,
            t!("shell-shortcut-copy-last-reply"),
            ["Ctrl", "Shift", "C"],
        )
        .note(t!("shell-shortcut-note-copy-last-reply")),
        ShortcutEntry::new(composer.clone(), t!("shell-shortcut-send-steer"), ["Enter"]),
        ShortcutEntry::new(
            composer.clone(),
            t!("shell-shortcut-send-now"),
            ["Ctrl", "Enter"],
        ),
        ShortcutEntry::new(
            composer.clone(),
            t!("shell-shortcut-recall-history"),
            ["Up"],
        )
        .note(t!("shell-shortcut-note-recall-history")),
        ShortcutEntry::new(
            composer.clone(),
            t!("shell-palette-prompt-history"),
            ["Ctrl", "Shift", "R"],
        ),
        ShortcutEntry::new(composer.clone(), t!("shell-shortcut-undo"), ["Ctrl", "Z"]),
        ShortcutEntry::new(composer.clone(), t!("shell-shortcut-redo"), ["Ctrl", "Y"])
            .alt_chord(["Ctrl", "Shift", "Z"]),
        ShortcutEntry::new(
            composer.clone(),
            t!("shell-shortcut-paste-plain"),
            ["Ctrl", "Shift", "V"],
        ),
        ShortcutEntry::new(composer.clone(), t!("shell-shortcut-slash-commands"), ["/"]),
        ShortcutEntry::new(composer.clone(), t!("shell-shortcut-mention-files"), ["@"]),
        ShortcutEntry::new(composer, t!("shell-shortcut-voice-input"), ["Alt", "V"])
            .note(t!("shell-shortcut-note-voice-input")),
        ShortcutEntry::new(app, t!("shell-shortcut-quit"), ["Ctrl", "Q"]),
    ]
}
