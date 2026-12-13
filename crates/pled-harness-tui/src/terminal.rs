//! Terminal setup/teardown: raw mode, alt screen, bracketed paste, mouse capture
//! (`ui.mouse`), keyboard enhancement flags when supported (so `shift+enter` and
//! `alt+arrows` arrive), focus reports (the attention signal, `notify`), the
//! window title saved and restored, a panic hook that restores the terminal. Frames are
//! bracketed in DEC 2026 synchronized output (`begin_sync`/`end_sync`) so the
//! terminal presents a finished frame instead of a half-painted one.
//!
//! # Windows
//!
//! crossterm does not parse VT input there: it reads console input records
//! (`ReadConsoleInput`), and turns the output VT processing on by itself with
//! the first ANSI command (`EnterAlternateScreen`, which runs before any raw
//! write here). That changes three things, all handled by [`VT_INPUT`]:
//!
//! - **kitty keyboard flags** are never pushed (crossterm answers
//!   `supports_keyboard_enhancement() == false` and rejects the commands).
//!   Windows Terminal still delivers full modifiers and Press/Release through
//!   the records, so `shift+enter`, `alt+arrows` and `ctrl+,` arrive; a bare
//!   Shift tap never does (the footer already falls back to `ctrl+,`, see
//!   `double_shift`). Alacritty and conhost send no `win32-input-mode`:
//!   there `shift+enter` is a plain `enter` — use `alt+enter` (not in Windows
//!   Terminal, which takes it for fullscreen) or rebind `newline`.
//! - **bracketed paste** is not enabled: its `ESC [ 200 ~` markers would
//!   arrive as typed characters. A paste arrives as key events instead, and
//!   `paste_burst` keeps its newlines from submitting the prompt.
//! - **resize** needs no signal: crossterm raises `Event::Resize` from the
//!   console's window-buffer-size records.

use std::io::{Stdout, Write};

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

/// DEC 2026 synchronized-output begin: the terminal buffers output and
/// presents it atomically when the matching end arrives (the Devin CLI emits
/// the same pair, which is why its frames never tear). Terminals that do not
/// implement the mode ignore the private sequence, so no probe is needed.
const SYNC_BEGIN: &[u8] = b"\x1b[?2026h";

/// DEC 2026 synchronized-output end. Written defensively on every teardown
/// path — dying between begin and end would otherwise leave the terminal
/// frozen in synchronized mode with later output never presented.
const SYNC_END: &[u8] = b"\x1b[?2026l";

/// Delete every kitty image on teardown (exit, panic, suspend). Uppercase
/// `d=A` also frees the image data on the terminal side, not only the
/// placements; `q=2` keeps the terminal from answering. Terminals without
/// kitty graphics ignore the APC.
const KITTY_DELETE_ALL: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

/// XTWINOPS: save the window title on the terminal's title stack at start…
const TITLE_PUSH: &[u8] = b"\x1b[22;2t";

/// …and put it back on teardown, so the title `notify` sets does not outlive
/// Pled Harness. Terminals without a title stack ignore both.
const TITLE_POP: &[u8] = b"\x1b[23;2t";

/// The terminal's input is a VT byte stream that crossterm parses, so the kitty
/// keyboard flags and bracketed paste exist. False on Windows (see the module
/// docs): the commands there are errors, which `?` would turn into a failed
/// start, and a failing command also swallows the ones queued after it.
const VT_INPUT: bool = cfg!(not(windows));

/// The kitty flags pushed on entry and after a suspend, `None` when the input
/// has no kitty protocol. REPORT_EVENT_TYPES + REPORT_ALL_KEYS_AS_ESCAPE_CODES:
/// Press/Repeat/Release arrive distinctly and a bare Shift press is an event —
/// the double-Shift menu gesture needs both (§4.2). `keys::handle_key` drops
/// Release events; Repeat runs the same action as Press so a held key
/// auto-repeats (auto-scroll, held-char typing).
fn keyboard_flags() -> Option<KeyboardEnhancementFlags> {
    VT_INPUT.then_some(
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
            | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
            | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES,
    )
}

/// Alternate screen, plus bracketed paste where the input has it.
fn enter_screen(stdout: &mut Stdout) -> std::io::Result<()> {
    execute!(stdout, EnterAlternateScreen)?;
    if VT_INPUT {
        execute!(stdout, EnableBracketedPaste)?;
    }
    Ok(())
}

/// The inverse of [`enter_screen`].
fn leave_screen(stdout: &mut Stdout) -> std::io::Result<()> {
    if VT_INPUT {
        execute!(stdout, DisableBracketedPaste)?;
    }
    execute!(stdout, LeaveAlternateScreen)
}

/// Pop the keyboard flags (when they were pushed) and stop focus reports.
fn pop_input_modes(stdout: &mut Stdout) {
    if keyboard_flags().is_some() {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(stdout, DisableFocusChange);
}

struct EnterGuard {
    active: bool,
}

impl Drop for EnterGuard {
    fn drop(&mut self) {
        if self.active {
            restore_on_panic();
        }
    }
}

pub struct TerminalGuard {
    pub terminal: Terminal<CrosstermBackend<Stdout>>,
    mouse: bool,
}

impl TerminalGuard {
    pub fn enter(mouse: bool) -> std::io::Result<Self> {
        enable_raw_mode()?;
        let mut enter_guard = EnterGuard { active: true };
        let mut stdout = std::io::stdout();
        enter_screen(&mut stdout)?;
        let _ = stdout.write_all(TITLE_PUSH);
        let _ = execute!(stdout, EnableFocusChange);

        if mouse {
            let _ = execute!(stdout, EnableMouseCapture);
        }

        // The push is unconditional where it exists: `supports_keyboard_enhancement()`
        // blocks up to 2 s waiting for a terminal reply, which is the whole
        // first-frame budget, and terminals without the kitty protocol ignore
        // the sequence (same choice as codex).
        if let Some(flags) = keyboard_flags() {
            let _ = execute!(stdout, PushKeyboardEnhancementFlags(flags));
        }

        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_on_panic();
            prev_hook(info);
        }));

        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        enter_guard.active = false;

        Ok(Self { terminal, mouse })
    }

    pub fn mouse_enabled(&self) -> bool {
        self.mouse
    }

    pub fn set_mouse(&mut self, enabled: bool) -> std::io::Result<()> {
        if enabled == self.mouse {
            return Ok(());
        }
        let mut stdout = std::io::stdout();
        if enabled {
            execute!(stdout, EnableMouseCapture)?;
        } else {
            execute!(stdout, DisableMouseCapture)?;
        }
        self.mouse = enabled;
        Ok(())
    }

    /// Open a DEC 2026 synchronized update around the next `terminal.draw`.
    /// Best effort: write errors are ignored exactly like `clear_image_area`
    /// treats its escape — the worst outcome is a torn frame, not a panic.
    /// Written through `std::io::stdout()` — the same shared handle the
    /// crossterm backend writes frames to — so the ordering against the
    /// backend's own buffered output is deterministic.
    pub fn begin_sync(&mut self) {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(SYNC_BEGIN);
        let _ = stdout.flush();
    }

    /// Close the synchronized update opened by [`Self::begin_sync`], then
    /// flush so the frame and the end marker go out together.
    pub fn end_sync(&mut self) {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(SYNC_END);
        let _ = stdout.flush();
    }

    /// Write escape sequences built outside the frame (notifications, the
    /// window title) between frames. Best effort, like `begin_sync`.
    pub fn write_raw(&mut self, bytes: &[u8]) {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(bytes);
        let _ = stdout.flush();
    }

    /// Apply font configuration using the terminal backend writer.
    pub fn apply_font(&mut self, cfg: &pled_harness_types::FontConfig) -> crate::font::FontOutcome {
        let control = crate::font::detect();
        crate::font::apply_with_writer(cfg, control, self.terminal.backend_mut())
    }
}

/// Pixel size of a terminal cell from the window size (`TIOCGWINSZ`): a
/// syscall, not a terminal query, so it costs nothing at rest. The fallback
/// when the terminal does not report pixels.
pub fn cell_px() -> pled_harness_image::CellPx {
    match crossterm::terminal::window_size() {
        Ok(size) => pled_harness_image::CellPx::from_window(
            size.width,
            size.height,
            size.columns,
            size.rows,
        ),
        Err(_) => pled_harness_image::CellPx::FALLBACK,
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = std::io::stdout();
        // SYNC_END first: if drop raced an open synchronized update, later
        // teardown output must not stay buffered in the frozen mode.
        let _ = stdout.write_all(SYNC_END);
        let _ = stdout.write_all(KITTY_DELETE_ALL);
        let _ = stdout.write_all(TITLE_POP);
        let _ = stdout.flush();
        pop_input_modes(&mut stdout);
        if self.mouse {
            let _ = execute!(stdout, DisableMouseCapture);
        }
        let _ = leave_screen(&mut stdout);
        let _ = disable_raw_mode();
        let _ = self.terminal.show_cursor();
    }
}

/// Restore the terminal from a panic hook (best effort, never panics).
pub fn restore_on_panic() {
    let mut stdout = std::io::stdout();
    // SYNC_END first: a panic between begin_sync and end_sync must not leave
    // the terminal frozen in synchronized mode.
    let _ = stdout.write_all(SYNC_END);
    let _ = stdout.write_all(KITTY_DELETE_ALL);
    let _ = stdout.write_all(TITLE_POP);
    let _ = stdout.flush();
    pop_input_modes(&mut stdout);
    let _ = execute!(stdout, DisableMouseCapture);
    let _ = leave_screen(&mut stdout);
    let _ = disable_raw_mode();
}

/// Suspend the TUI: leave alternate screen and raw mode so child processes (e.g. editor) can run.
pub fn suspend(mouse: bool) -> std::io::Result<()> {
    let mut guard = EnterGuard { active: true };
    let mut stdout = std::io::stdout();
    // SYNC_END first: suspend may run while a synchronized update is open,
    // and the child's output must reach the screen.
    let _ = stdout.write_all(SYNC_END);
    let _ = stdout.write_all(KITTY_DELETE_ALL);
    let _ = stdout.flush();
    pop_input_modes(&mut stdout);
    if mouse {
        let _ = execute!(stdout, DisableMouseCapture);
    }
    leave_screen(&mut stdout)?;
    disable_raw_mode()?;
    guard.active = false;
    Ok(())
}

/// Resume the TUI: re-enter raw mode and alternate screen after child process finishes.
pub fn resume(mouse: bool) -> std::io::Result<()> {
    enable_raw_mode()?;
    let mut guard = EnterGuard { active: true };
    let mut stdout = std::io::stdout();
    enter_screen(&mut stdout)?;
    let _ = execute!(stdout, EnableFocusChange);
    if mouse {
        let _ = execute!(stdout, EnableMouseCapture);
    }
    if let Some(flags) = keyboard_flags() {
        let _ = execute!(stdout, PushKeyboardEnhancementFlags(flags));
    }
    guard.active = false;
    Ok(())
}

struct SuspendGuard {
    mouse: bool,
    active: bool,
}

impl Drop for SuspendGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = resume(self.mouse);
        }
    }
}

/// Run a closure with the TUI suspended, restoring the terminal state afterwards.
pub fn run_suspended<F, R>(mouse: bool, f: F) -> std::io::Result<R>
where
    F: FnOnce() -> R,
{
    suspend(mouse)?;
    let mut guard = SuspendGuard {
        mouse,
        active: true,
    };
    let result = f();
    resume(mouse)?;
    guard.active = false;
    Ok(result)
}
