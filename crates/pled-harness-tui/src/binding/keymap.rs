//! Active keymap configuration, lookup and customization.

use std::collections::{BTreeMap, BTreeSet};

use crossterm::event::KeyEvent;
use pled_harness_i18n::t;
use pled_harness_types::KeysConfig;

use super::{ACTION_NAMES, Action, Binding, format_binding, matches_key, parse_binding};

#[path = "defaults.rs"]
mod defaults;

/// The active keymap mapping `Action` to a list of `Binding`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    bindings: BTreeMap<Action, Vec<Binding>>,
    overrides: BTreeSet<Action>,
}

impl Keymap {
    /// Build keymap from `KeysConfig`, returning warnings for unknown actions or invalid syntax.
    pub fn from_config(cfg: &KeysConfig) -> (Self, Vec<String>) {
        let mut keymap = Self::defaults();
        let mut warnings = Vec::new();

        for (action_name, spec) in &cfg.bindings {
            let matched_action = Self::action_names()
                .iter()
                .find(|(name, _)| *name == action_name.as_str())
                .map(|(_, action)| *action);

            match matched_action {
                Some(action) => {
                    // `keys.<action> = ""` is an explicit unbind — the only
                    // spelling that keeps an action keyless across restarts
                    // (the capture takeover writes it, §5.4).
                    if spec.trim().is_empty() {
                        keymap.set_bindings(action, Vec::new());
                        continue;
                    }
                    // A spec may carry several chords: "alt+up,ctrl+k".
                    let mut parsed = Vec::new();
                    let mut rejected = Vec::new();
                    for part in spec.split(',') {
                        match parse_binding(part) {
                            Ok(binding) => parsed.push(binding),
                            Err(err) => {
                                let msg = t!(
                                    "tui-keymap-invalid-binding",
                                    action = action_name,
                                    binding = part,
                                    error = err.to_string()
                                );
                                log::warn!("rejected {msg}");
                                rejected.push(msg);
                            }
                        }
                    }
                    warnings.extend(rejected);
                    if parsed.is_empty() {
                        // Nothing usable — keep the factory binding.
                        continue;
                    }
                    keymap.set_bindings(action, parsed);
                }
                None => {
                    log::warn!("rejected unknown key action from config: '{action_name}'");
                    warnings.push(t!("tui-keymap-unknown-action", action = action_name));
                }
            }
        }

        (keymap, warnings)
    }

    /// Consult keymap for which action matches the given key event.
    pub fn action_for(&self, key: KeyEvent) -> Option<Action> {
        for &(_, action) in Self::action_names() {
            if let Some(bindings) = self.bindings.get(&action) {
                for b in bindings {
                    if matches_key(b, key) {
                        return Some(action);
                    }
                }
            }
        }
        None
    }

    /// Current bindings configured for the action.
    pub fn bindings_for(&self, action: Action) -> &[Binding] {
        self.bindings.get(&action).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The key a hint should name for `action` — its first binding, spelled
    /// the way `/keys` spells it. `None` when the action is unbound, so a hint
    /// drops the item instead of naming a key that does nothing.
    pub fn hint(&self, action: Action) -> Option<String> {
        self.bindings_for(action).first().map(format_binding)
    }

    /// Stable list of action names and action variants.
    pub fn action_names() -> &'static [(&'static str, Action)] {
        ACTION_NAMES
    }

    /// Override the binding for an action.
    pub fn set_binding(&mut self, action: Action, binding: Binding) {
        self.set_bindings(action, vec![binding]);
    }

    /// Replace the action's whole binding list — the multi-chord form of
    /// [`set_binding`]; an empty list unbinds the action.
    pub fn set_bindings(&mut self, action: Action, bindings: Vec<Binding>) {
        self.bindings.insert(action, bindings);
        self.overrides.insert(action);
    }

    /// Drop `binding` from the action's list — the in-memory half of a
    /// capture takeover (§5.4). `true` when a binding was actually removed.
    /// What remains differs from the factory set, so the action is marked
    /// overridden — the caller persists exactly this remainder.
    pub fn remove_binding(&mut self, action: Action, binding: &Binding) -> bool {
        let Some(list) = self.bindings.get_mut(&action) else {
            return false;
        };
        let before = list.len();
        list.retain(|b| b != binding);
        if list.len() == before {
            return false;
        }
        self.overrides.insert(action);
        true
    }

    /// Reset an action to its default bindings.
    pub fn reset_default(&mut self, action: Action) {
        if let Some(def) = Self::defaults().bindings.remove(&action) {
            self.bindings.insert(action, def);
        }
        self.overrides.remove(&action);
    }

    /// Check if an action's binding has been customized.
    pub fn is_overridden(&self, action: Action) -> bool {
        self.overrides.contains(&action)
    }

    /// Check if a proposed binding conflicts with another action's binding.
    /// Only scopes that can resolve the same key event compete (§5.4): a
    /// picker-local chord never races a global one, so `alt+f` on
    /// `model_picker_favorite` does not collide with `files_overlay`.
    pub fn find_conflict(
        &self,
        candidate: &Binding,
        for_action: Action,
    ) -> Option<(&'static str, Action)> {
        for &(name, act) in Self::action_names() {
            if act == for_action || !act.scope().overlaps(for_action.scope()) {
                continue;
            }
            if let Some(bindings) = self.bindings.get(&act) {
                for b in bindings {
                    if b == candidate {
                        return Some((name, act));
                    }
                }
            }
        }
        None
    }
}
