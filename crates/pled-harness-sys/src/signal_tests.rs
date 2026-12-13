use super::*;

#[tokio::test]
async fn empty_set_never_fires() {
    let mut signals = ShutdownSignals::install(&[]).expect("install");
    let fired = tokio::time::timeout(std::time::Duration::from_millis(50), signals.recv()).await;
    assert!(fired.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn delivers_the_raised_signal_with_its_reason() {
    let mut signals = ShutdownSignals::install(&[
        ShutdownReason::Terminate,
        ShutdownReason::Interrupt,
        ShutdownReason::Hangup,
    ])
    .expect("install");
    for (signo, reason) in [
        (libc::SIGTERM, ShutdownReason::Terminate),
        (libc::SIGHUP, ShutdownReason::Hangup),
        (libc::SIGINT, ShutdownReason::Interrupt),
    ] {
        // SAFETY: raising a signal that this test installed a handler for.
        assert_eq!(unsafe { libc::raise(signo) }, 0);
        let got = tokio::time::timeout(std::time::Duration::from_secs(5), signals.recv())
            .await
            .expect("signal delivered");
        assert_eq!(got, reason);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn installs_every_reason() {
    ShutdownSignals::install(&[
        ShutdownReason::Interrupt,
        ShutdownReason::Terminate,
        ShutdownReason::Hangup,
    ])
    .expect("install");
}

#[cfg(windows)]
#[tokio::test]
async fn session_end_message_delivers_terminate() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_ENDSESSION};

    let mut signals = ShutdownSignals::install(&[ShutdownReason::Terminate]).expect("install");
    let class: Vec<u16> = crate::session_end::CLASS
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: a NUL-terminated class name; the window belongs to this process.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    assert!(!hwnd.is_null(), "session-end window exists");
    // Posted, not sent: the handler holds the message until the process exits.
    // SAFETY: a valid window handle and a message without pointers.
    assert_ne!(unsafe { PostMessageW(hwnd, WM_ENDSESSION, 1, 0) }, 0);
    let got = tokio::time::timeout(std::time::Duration::from_secs(5), signals.recv())
        .await
        .expect("session end delivered");
    assert_eq!(got, ShutdownReason::Terminate);
}
