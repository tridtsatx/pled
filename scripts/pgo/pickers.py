"""Key sequences that open the pickers and type into them (python3 stdlib only).

The model palette, the search, the file mention and the sessions menu in the TUI; the model picker, the
palette, the folder picker and the file mention in the GUI. Each picker is filtered by typing one key
at a time (the fuzzy match runs on every keystroke), moved with the arrows and closed with Esc: a
pick is never confirmed, since that would switch model or session. The driver (train.py) starts the
session with scenarios.PICKERS_* and quits afterwards.
"""

import time

from terminal import ALT_F, ALT_P, BACKSPACE, CTRL_COMMA, CTRL_P, CTRL_U, DOWN, ENTER, ESC, TAB, UP


def tap(term, key, quiet=0.4):
    term.send(key)
    term.drain(quiet=quiet, limit=quiet * 5)


def dismiss(term, title):
    """Esc until the overlay titled `title` is gone (the first Esc of the model palette only clears its query)."""
    for _ in range(3):
        tap(term, ESC, 0.8)
        if title not in term.text():
            return


def typing(term, text):
    for char in text:
        tap(term, char.encode(), quiet=0.08)


def drive_tui(term):
    """Runs the TUI picker sequence on a terminal whose session has settled."""
    term.type("/model")
    tap(term, ENTER, 0.8)
    typing(term, "pg")
    for key in (DOWN, DOWN, DOWN, UP, BACKSPACE, BACKSPACE):
        tap(term, key)
    typing(term, "scn")
    tap(term, TAB)
    dismiss(term, "─ Models ─")

    tap(term, ALT_P, 0.8)
    typing(term, "aux")
    dismiss(term, "─ Models ─")

    tap(term, CTRL_P, 0.8)
    typing(term, "pgo")
    dismiss(term, "Menu › Sessions")

    tap(term, ALT_F, 0.8)
    tap(term, DOWN)
    dismiss(term, "Menu › Files")

    tap(term, CTRL_COMMA, 0.8)
    typing(term, "pars")
    for key in (DOWN, UP, BACKSPACE, BACKSPACE):
        tap(term, key)
    typing(term, "cargo")
    tap(term, DOWN)
    dismiss(term, "─ Search ─")

    tap(term, CTRL_U)
    typing(term, "@par")
    time.sleep(0.5)
    term.drain(quiet=0.3, limit=2)
    tap(term, DOWN)
    tap(term, TAB)
    typing(term, " @Cargo")
    tap(term, DOWN)
    tap(term, CTRL_U)
    term.settle(limit=5, quiet=0.5)


def drive_gui(display, xdotool, pause=0.6):
    """Runs the GUI picker sequence; `xdotool(display, *argv)` is train.py's runner."""

    def keys(*names):
        for name in names:
            xdotool(display, "key", name)
            time.sleep(0.15)
        time.sleep(pause)

    def type_(text):
        xdotool(display, "type", "--delay", "90", text)
        time.sleep(pause)

    keys("alt+m")
    type_("scn")
    keys("Down", "Down", "Up", "Escape")

    keys("ctrl+k")
    type_("mod")
    keys("Down", "BackSpace", "BackSpace", "BackSpace")
    type_("ses")
    keys("Escape")

    keys("ctrl+o")
    type_("cr")
    keys("Down", "Tab", "Escape")

    type_("@par")
    keys("Down", "Tab", "ctrl+a", "BackSpace")
    type_("/mod")
    keys("Escape", "ctrl+a", "BackSpace")
