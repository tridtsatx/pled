//! Factory key bindings in their original action and chord order.

use std::collections::{BTreeMap, BTreeSet};

use crossterm::event::{KeyCode, KeyModifiers};

use super::Keymap;
use crate::binding::{Action, Binding};

impl Keymap {
    /// Return the default key bindings reproducing existing pled-harness-tui key bindings exactly.
    pub fn defaults() -> Self {
        let mut bindings = BTreeMap::new();
        // Spec §6/§7/§13: alt+b follows the selected agent, alt+f opens the file
        // overlay. The two were swapped here.
        bindings.insert(
            Action::FollowAgent,
            vec![Binding {
                code: KeyCode::Char('b'),
                mods: KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::FilesOverlay,
            vec![Binding {
                code: KeyCode::Char('f'),
                mods: KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::NextAgent,
            vec![
                Binding {
                    code: KeyCode::Down,
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('j'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::PrevAgent,
            vec![
                Binding {
                    code: KeyCode::Up,
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('k'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::SessionPicker,
            vec![Binding {
                code: KeyCode::Char('p'),
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::BgList,
            vec![Binding {
                code: KeyCode::Char('.'),
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::ScrollUp,
            vec![Binding {
                code: KeyCode::PageUp,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::ScrollDown,
            vec![Binding {
                code: KeyCode::PageDown,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::ScrollTop,
            vec![Binding {
                code: KeyCode::Home,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::ScrollBottom,
            vec![Binding {
                code: KeyCode::End,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::Cancel,
            vec![Binding {
                code: KeyCode::Esc,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::Submit,
            vec![Binding {
                code: KeyCode::Enter,
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::Newline,
            vec![
                Binding {
                    code: KeyCode::Enter,
                    mods: KeyModifiers::SHIFT,
                },
                Binding {
                    code: KeyCode::Enter,
                    mods: KeyModifiers::ALT,
                },
            ],
        );
        bindings.insert(
            Action::ClearInput,
            vec![Binding {
                code: KeyCode::Char('u'),
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::DeleteWordForward,
            vec![Binding {
                code: KeyCode::Delete,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::DeleteWordBack,
            vec![
                Binding {
                    code: KeyCode::Char('w'),
                    mods: KeyModifiers::CONTROL,
                },
                Binding {
                    code: KeyCode::Backspace,
                    mods: KeyModifiers::CONTROL,
                },
                Binding {
                    code: KeyCode::Backspace,
                    mods: KeyModifiers::ALT,
                },
            ],
        );
        // Readline-style prompt editing (§6): word jumps on ctrl+left/right,
        // whole-input boundaries on ctrl+up/down, logical-line delete on
        // alt+delete (its previous owner moved to ctrl+delete).
        bindings.insert(
            Action::MoveWordLeft,
            vec![Binding {
                code: KeyCode::Left,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::MoveWordRight,
            vec![Binding {
                code: KeyCode::Right,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::MoveStart,
            vec![Binding {
                code: KeyCode::Up,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::MoveEnd,
            vec![Binding {
                code: KeyCode::Down,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::DeleteLine,
            vec![Binding {
                code: KeyCode::Delete,
                mods: KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::StopAgent,
            vec![Binding {
                code: KeyCode::Char('s'),
                mods: KeyModifiers::NONE,
            }],
        );
        bindings.insert(
            Action::KillTask,
            vec![Binding {
                code: KeyCode::Char('k'),
                mods: KeyModifiers::NONE,
            }],
        );
        // shift+tab is the primary key; alt+m is the fallback for terminals that
        // never deliver a shifted Tab (kitty keyboard flags, multiplexers).
        bindings.insert(
            Action::CycleMode,
            vec![
                Binding {
                    code: KeyCode::Tab,
                    mods: KeyModifiers::SHIFT,
                },
                Binding {
                    code: KeyCode::BackTab,
                    mods: KeyModifiers::NONE,
                },
                Binding {
                    code: KeyCode::Char('m'),
                    mods: KeyModifiers::ALT,
                },
            ],
        );
        bindings.insert(
            Action::CopySelection,
            vec![Binding {
                code: KeyCode::Char('c'),
                mods: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            }],
        );
        // §6: the fold marker advertises this chord.
        bindings.insert(
            Action::ExpandOutput,
            vec![Binding {
                code: KeyCode::Char('o'),
                mods: KeyModifiers::CONTROL,
            }],
        );
        let digits = ['1', '2', '3', '4', '5', '6', '7', '8', '9'];
        let agent_actions = [
            Action::SelectAgent1,
            Action::SelectAgent2,
            Action::SelectAgent3,
            Action::SelectAgent4,
            Action::SelectAgent5,
            Action::SelectAgent6,
            Action::SelectAgent7,
            Action::SelectAgent8,
            Action::SelectAgent9,
        ];
        for (ch, act) in digits.iter().zip(agent_actions.iter()) {
            bindings.insert(
                *act,
                vec![Binding {
                    code: KeyCode::Char(*ch),
                    mods: KeyModifiers::ALT,
                }],
            );
        }
        let session_actions = [
            Action::SelectSession1,
            Action::SelectSession2,
            Action::SelectSession3,
            Action::SelectSession4,
            Action::SelectSession5,
            Action::SelectSession6,
            Action::SelectSession7,
            Action::SelectSession8,
            Action::SelectSession9,
        ];
        for (ch, act) in digits.iter().zip(session_actions.iter()) {
            bindings.insert(
                *act,
                vec![Binding {
                    code: KeyCode::Char(*ch),
                    mods: KeyModifiers::CONTROL | KeyModifiers::ALT,
                }],
            );
        }

        bindings.insert(
            Action::SubmitNow,
            vec![Binding {
                code: KeyCode::Enter,
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::RemoveQueued,
            vec![Binding {
                code: KeyCode::Char('q'),
                mods: KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::ClearQueue,
            vec![Binding {
                code: KeyCode::Char('q'),
                mods: KeyModifiers::ALT | KeyModifiers::SHIFT,
            }],
        );
        bindings.insert(
            Action::PasteImage,
            vec![Binding {
                code: KeyCode::Char('v'),
                mods: KeyModifiers::CONTROL | KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::RailOverlay,
            vec![Binding {
                code: KeyCode::Char('r'),
                mods: KeyModifiers::ALT,
            }],
        );
        bindings.insert(
            Action::ToggleZdr,
            vec![Binding {
                code: KeyCode::Char('z'),
                mods: KeyModifiers::ALT,
            }],
        );
        // alt+l — the notice lock. Global scope: the lock is worth flipping
        // from anywhere, and no other `alt+<letter>` chord claims the `l`.
        bindings.insert(
            Action::ToggleLock,
            vec![Binding {
                code: KeyCode::Char('l'),
                mods: KeyModifiers::ALT,
            }],
        );
        // ctrl+, — the keymap half of the menu-hub entry (§4.2); the other
        // half is the double-Shift detector, which is not a binding.
        bindings.insert(
            Action::Menu,
            vec![Binding {
                code: KeyCode::Char(','),
                mods: KeyModifiers::CONTROL,
            }],
        );
        // `?` on an empty prompt — Help. Both spellings: terminals disagree on
        // whether SHIFT rides along.
        bindings.insert(
            Action::Help,
            vec![
                Binding {
                    code: KeyCode::Char('?'),
                    mods: KeyModifiers::NONE,
                },
                Binding {
                    code: KeyCode::Char('?'),
                    mods: KeyModifiers::SHIFT,
                },
            ],
        );
        // ctrl+v and, where the terminal forwards it, ctrl+shift+v: image first, text otherwise.
        bindings.insert(
            Action::PasteClipboard,
            vec![
                Binding {
                    code: KeyCode::Char('v'),
                    mods: KeyModifiers::CONTROL,
                },
                Binding {
                    code: KeyCode::Char('v'),
                    mods: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                },
                Binding {
                    code: KeyCode::Char('V'),
                    mods: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                },
            ],
        );
        bindings.insert(
            Action::ModelPicker,
            vec![Binding {
                code: KeyCode::Char('p'),
                mods: KeyModifiers::ALT,
            }],
        );
        // §9.1: the model picker's per-model marks live on modifier chords so
        // letters always reach the query. alt is the primary spelling; the
        // ctrl chords are the fallback for terminals that eat alt.
        bindings.insert(
            Action::ModelPickerFavorite,
            vec![
                Binding {
                    code: KeyCode::Char('f'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('g'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::ModelPickerZdr,
            vec![
                Binding {
                    code: KeyCode::Char('z'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('y'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::HistorySearch,
            vec![Binding {
                code: KeyCode::Char('r'),
                mods: KeyModifiers::CONTROL,
            }],
        );
        bindings.insert(
            Action::ModelPickerRefresh,
            vec![Binding {
                code: KeyCode::Char('r'),
                mods: KeyModifiers::CONTROL,
            }],
        );
        // Letters in the palette are search text, so its account and filter
        // keys are chords too (alt first, ctrl for terminals that eat alt).
        // Logout is never `ctrl+d` — that chord quits everywhere else — and
        // the palette asks for a second press before it signs anyone out.
        bindings.insert(
            Action::ModelPickerKind,
            vec![
                Binding {
                    code: KeyCode::Char('k'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('k'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::ModelPickerAccount,
            vec![
                Binding {
                    code: KeyCode::Char('a'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('a'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        bindings.insert(
            Action::ModelPickerLogout,
            vec![
                Binding {
                    code: KeyCode::Char('x'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('x'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );
        // Never `ctrl+c`: that chord interrupts and quits before any overlay
        // sees it. `ctrl+e` is the fallback for terminals that eat alt.
        bindings.insert(
            Action::ModelPickerCompaction,
            vec![
                Binding {
                    code: KeyCode::Char('c'),
                    mods: KeyModifiers::ALT,
                },
                Binding {
                    code: KeyCode::Char('e'),
                    mods: KeyModifiers::CONTROL,
                },
            ],
        );

        Self {
            bindings,
            overrides: BTreeSet::new(),
        }
    }
}
