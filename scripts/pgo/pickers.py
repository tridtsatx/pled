"""Key sequences that open the pickers and type into them (python3 stdlib only).

The GUI session starts with scenarios.PICKERS_GUI. Filter the model picker, palette, folder picker
and file mentions one keystroke at a time, then dismiss them without switching models or sessions.
"""

import time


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
