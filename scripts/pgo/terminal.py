"""A pled TUI under a pseudo-terminal: starts it, sends keys, drains and reads the screen."""

import fcntl
import os
import pty
import select
import signal
import struct
import termios
import time

from vtscreen import Screen

PAGE_UP = b"\x1b[5~"
PAGE_DOWN = b"\x1b[6~"
HOME = b"\x1b[H"
END = b"\x1b[F"
ENTER = b"\r"
ESC = b"\x1b"
TAB = b"\t"
BACKSPACE = b"\x7f"
UP = b"\x1b[A"
DOWN = b"\x1b[B"
CTRL_U = b"\x15"
CTRL_P = b"\x10"  # the sessions menu
ALT_P = b"\x1bp"  # the model palette
ALT_F = b"\x1bf"  # the files menu
CTRL_COMMA = b"\x1b[44;5u"  # the search (CSI u: a terminal cannot send it as one byte)


def wheel(up, column=60, row=20):
    """An SGR mouse wheel event; the TUI enables mouse capture."""
    return b"\x1b[<%d;%d;%dM" % (64 if up else 65, column, row)


class Terminal:
    def __init__(self, argv, env, cwd, rows=45, cols=140):
        self.rows, self.cols = rows, cols
        self.screen = Screen(cols, rows)
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            try:
                os.chdir(cwd)
                os.execve(argv[0], argv, env)
            finally:
                os._exit(127)
        self.resize(rows, cols)
        os.set_blocking(self.fd, False)
        self.status = None

    def resize(self, rows, cols):
        self.rows, self.cols = rows, cols
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.screen = Screen(cols, rows)
        try:
            os.kill(self.pid, signal.SIGWINCH)
        except OSError:
            pass

    def send(self, data):
        os.write(self.fd, data)

    def type(self, text):
        for start in range(0, len(text), 16):
            self.send(text[start : start + 16].encode())
            self.drain(quiet=0.02, limit=0.2)
        # The TUI reads text arriving together with a newline as a paste, which does not
        # submit: pause like a person before the Enter.
        self.drain(quiet=0.6, limit=2.0)

    def drain(self, quiet, limit):
        """Reads until the child has been silent for `quiet` seconds, or `limit` seconds passed."""
        deadline = time.monotonic() + limit
        last_data = time.monotonic()
        while time.monotonic() < deadline and time.monotonic() - last_data < quiet:
            ready, _, _ = select.select([self.fd], [], [], 0.05)
            if not ready:
                continue
            try:
                chunk = os.read(self.fd, 65536)
            except (BlockingIOError, InterruptedError):
                continue
            except OSError:
                return False
            if not chunk:
                return False
            self.screen.feed(chunk.decode("utf-8", "replace"))
            last_data = time.monotonic()
        return True

    def settle(self, limit=90.0, quiet=2.0):
        """Waits for the screen to stop changing: the turn is over and the frame is drawn."""
        return self.drain(quiet, limit)

    def text(self):
        return self.screen.text()

    def wait_exit(self, limit=30.0):
        """True once the child has exited by itself with status 0."""
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            self.drain(quiet=0.2, limit=0.3)
            done, status = os.waitpid(self.pid, os.WNOHANG)
            if done:
                self.status = status
                return os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0
        return False

    def kill(self):
        """Last resort; a killed instrumented binary writes no profile."""
        if self.status is None:
            try:
                os.kill(self.pid, signal.SIGKILL)
                os.waitpid(self.pid, 0)
            except OSError:
                pass
        try:
            os.close(self.fd)
        except OSError:
            pass
