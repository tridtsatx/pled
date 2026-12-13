//! Pure state machine governing `/` command and `@` file completion popup visibility,
//! `Esc` / outside-click dismissal, caret exit, and reopening only on a new trigger edit.

use super::logic::{Trigger, TriggerKey, detect_trigger};

/// Pure visibility/dismissal state for the composer completion popup.
///
/// Invariants:
/// - `Esc` or outside click calls [`Self::dismiss`], closing the active popup and remembering its
///   [`TriggerKey`] so continuing to type inside the same dismissed token does not reopen it.
/// - Pure caret movement ([`Self::on_caret_move`]) closes an open popup if the caret leaves the
///   trigger token, and never opens a popup by itself.
/// - Editing text ([`Self::on_text_edit`]) clears a remembered dismissal once the dismissed token
///   is deleted or ends (e.g. whitespace typed), and opens the popup when a new trigger is typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriggerMenuState {
    active: Option<Trigger>,
    dismissed: Option<TriggerKey>,
}

impl TriggerMenuState {
    /// Returns `true` while a completion popup should be displayed.
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    /// Returns the currently active trigger, if the popup is open.
    pub fn active(&self) -> Option<&Trigger> {
        self.active.as_ref()
    }

    /// Returns the currently remembered dismissed trigger key, if any.
    pub fn dismissed_key(&self) -> Option<TriggerKey> {
        self.dismissed
    }

    /// Reconciles popup state after a text edit (typing, backspace, delete, paste, IME commit).
    ///
    /// Returns `(changed, key_changed)` so callers know whether to re-filter items and/or reset
    /// the highlighted row index.
    pub fn on_text_edit(&mut self, text: &str, caret: usize) -> (bool, bool) {
        let next = detect_trigger(text, caret);
        if let Some(ref trig) = next {
            if self.dismissed == Some(trig.key()) {
                let was_open = self.active.take().is_some();
                return (was_open, was_open);
            }
            // User typed a new trigger (or edited an active trigger).
            self.dismissed = None;
        } else {
            // Trigger token was deleted or ended by whitespace; allow reopening on a new trigger.
            self.dismissed = None;
        }

        let changed = self.active != next;
        let key_changed = self.active.as_ref().map(Trigger::key) != next.as_ref().map(Trigger::key);
        self.active = next;
        (changed, key_changed)
    }

    /// Reconciles popup state after pure caret/selection movement (arrow keys, mouse click/drag).
    ///
    /// Keeps an already-open popup open while the caret stays inside the same trigger token,
    /// closes it as soon as the caret leaves that token, and never opens a closed popup.
    pub fn on_caret_move(&mut self, text: &str, caret: usize) -> (bool, bool) {
        let Some(prev) = self.active.as_ref() else {
            return (false, false);
        };
        let next = detect_trigger(text, caret);
        match next {
            Some(trig) if trig.key() == prev.key() => {
                let changed = self.active.as_ref() != Some(&trig);
                self.active = Some(trig);
                (changed, false)
            }
            _ => {
                self.active = None;
                (true, true)
            }
        }
    }

    /// Dismisses the active popup (on `Esc` or outside click), remembering its token identity so
    /// further typing in the same token will not reopen it. Returns `true` if a popup was open.
    pub fn dismiss(&mut self) -> bool {
        let Some(trig) = self.active.take() else {
            return false;
        };
        self.dismissed = Some(trig.key());
        true
    }

    /// Resets both active and dismissed state (on submit, clear, or programmatic `set_text`).
    pub fn reset(&mut self) {
        self.active = None;
        self.dismissed = None;
    }
}
