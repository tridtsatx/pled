"""Minimal VT100 screen model for verifying TUI output in tests and benches.

Handles what ratatui/crossterm emit: CUP, CUU/CUD/CUF/CUB, EL/ED, SGR (ignored),
private modes (ignored), OSC (skipped), plain text with wide chars. Enough to read
back the rendered screen from a pty.
"""

import re
import unicodedata


class Screen:
    def __init__(self, cols: int, rows: int):
        self.cols, self.rows = cols, rows
        self.grid = [[" "] * cols for _ in range(rows)]
        self.x = self.y = 0
        self._pending = ""

    def feed(self, data: str) -> None:
        data = self._pending + data
        self._pending = ""
        i = 0
        n = len(data)
        while i < n:
            ch = data[i]
            if ch == "\x1b":
                m = re.match(r"\x1b\[([0-9;?]*)([A-Za-z@`])", data[i:])
                if m:
                    self._csi(m.group(1), m.group(2))
                    i += m.end()
                    continue
                m = re.match(r"\x1b\][^\x07\x1b]*(\x07|\x1b\\)", data[i:])
                if m:
                    i += m.end()
                    continue
                m = re.match(r"\x1b[()][A-Za-z0-9]|\x1b[=>78DEHM]", data[i:])
                if m:
                    i += m.end()
                    continue
                if n - i < 16:
                    self._pending = data[i:]
                    return
                i += 1
                continue
            if ch == "\r":
                self.x = 0
            elif ch == "\n":
                self.y = min(self.rows - 1, self.y + 1)
            elif ch == "\b":
                self.x = max(0, self.x - 1)
            elif ch >= " ":
                self._put(ch)
            i += 1

    def _put(self, ch: str) -> None:
        if self.x >= self.cols:
            self.x = 0
            self.y = min(self.rows - 1, self.y + 1)
        self.grid[self.y][self.x] = ch
        wide = unicodedata.east_asian_width(ch) in ("W", "F")
        self.x += 2 if wide else 1

    def _csi(self, params: str, final: str) -> None:
        if params.startswith("?"):
            return
        nums = [int(p) if p else 0 for p in params.split(";")] if params else []
        a = nums[0] if nums else 0
        b = nums[1] if len(nums) > 1 else 0
        if final == "H" or final == "f":
            self.y = max(0, min(self.rows - 1, (a or 1) - 1))
            self.x = max(0, min(self.cols - 1, (b or 1) - 1))
        elif final == "A":
            self.y = max(0, self.y - (a or 1))
        elif final == "B":
            self.y = min(self.rows - 1, self.y + (a or 1))
        elif final == "C":
            self.x = min(self.cols - 1, self.x + (a or 1))
        elif final == "D":
            self.x = max(0, self.x - (a or 1))
        elif final == "G":
            self.x = max(0, min(self.cols - 1, (a or 1) - 1))
        elif final == "J":
            if a == 2 or a == 3:
                self.grid = [[" "] * self.cols for _ in range(self.rows)]
            elif a == 0:
                for yy in range(self.y, self.rows):
                    start = self.x if yy == self.y else 0
                    for xx in range(start, self.cols):
                        self.grid[yy][xx] = " "
        elif final == "K":
            if a == 0:
                for xx in range(self.x, self.cols):
                    self.grid[self.y][xx] = " "
            elif a == 2:
                self.grid[self.y] = [" "] * self.cols

    def text(self) -> str:
        return "\n".join("".join(row).rstrip() for row in self.grid)
