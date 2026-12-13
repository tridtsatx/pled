//! Windows logoff and shutdown through a hidden window.
//!
//! A process that has loaded `user32.dll` (pled does: the GUI and the clipboard link it) is
//! not sent `CTRL_LOGOFF_EVENT`/`CTRL_SHUTDOWN_EVENT`; it learns that the session ends from
//! `WM_QUERYENDSESSION`/`WM_ENDSESSION`, which go to top-level windows only. A process
//! without one is terminated without notice. So one invisible top-level window per
//! process, on a thread of its own that sleeps in `GetMessageW` (no timer), turns
//! `WM_ENDSESSION` into a notification for every subscriber.

use std::io;
use std::sync::{Mutex, PoisonError};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    TranslateMessage, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
};

/// The window class, also its title (tests find the window by it).
pub(crate) const CLASS: &str = "PledSessionEnd";

/// `None` until the window exists; then one sender per subscriber.
static SUBSCRIBERS: Mutex<Option<Vec<UnboundedSender<()>>>> = Mutex::new(None);

/// A receiver that gets one message when the session ends. The first call creates the
/// window and fails when it cannot.
pub(crate) fn subscribe() -> io::Result<UnboundedReceiver<()>> {
    let mut subscribers = SUBSCRIBERS.lock().unwrap_or_else(PoisonError::into_inner);
    if subscribers.is_none() {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("pled-session-end".into())
            .stack_size(64 * 1024)
            .spawn(move || run_window(&ready_tx))?;
        ready_rx
            .recv()
            .map_err(|_| io::Error::other("session-end window thread exited"))??;
        *subscribers = Some(Vec::new());
    }
    let (tx, rx) = unbounded_channel();
    if let Some(list) = subscribers.as_mut() {
        // Dropped `ShutdownSignals` leave closed senders behind.
        list.retain(|tx| !tx.is_closed());
        list.push(tx);
    }
    Ok(rx)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn run_window(ready: &std::sync::mpsc::Sender<io::Result<()>>) {
    let class = wide(CLASS);
    // SAFETY: plain Win32 calls with a NUL-terminated class name that outlives the window
    // (this thread owns it until it ends) and zeroed POD structs.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        if RegisterClassW(&wc) == 0 {
            let _ = ready.send(Err(io::Error::last_os_error()));
            return;
        }
        // No parent: a top-level window (a message-only one misses the broadcast); no
        // WS_VISIBLE, so it never shows.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            let _ = ready.send(Err(io::Error::last_os_error()));
            return;
        }
        let _ = ready.send(Ok(()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        // Never veto: the daemon has no unsaved state to ask the user about.
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION if wparam != 0 => {
            let delivered = {
                let subscribers = SUBSCRIBERS.lock().unwrap_or_else(PoisonError::into_inner);
                subscribers
                    .iter()
                    .flatten()
                    .filter(|tx| tx.send(()).is_ok())
                    .count()
            };
            // Returning lets Windows end the session at once; holding the message gives
            // the subscribers the system's grace period (as tokio does for console events).
            // The process exit ends this thread.
            if delivered > 0 {
                loop {
                    std::thread::park();
                }
            }
            0
        }
        // SAFETY: the arguments Windows passed to this window procedure.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
