//! Pled Harness Remote Control for Android: a phone app that drives the Pled Harness daemon on
//! Termux, Shizuku, or a paired remote computer (end-to-end encrypted), built on GPUI's Android
//! platform.
//!
//! The crate is a shared library that the Android wrapper app's `GameActivity` loads; `android_main`
//! below is its entry point. Everything else is portable: the pure logic (`chat`, `hosts`,
//! `markdown`, `list_patch`, `format`) is unit-tested on the host, and the UI type-checks there
//! too, so `cargo check --workspace` on Linux covers the whole crate.

pub mod app;
pub mod chat;
pub mod conn;
pub mod format;
pub mod hosts;
pub mod list_patch;
pub mod markdown;
pub mod net;
pub mod pairing;
pub mod phone;
#[cfg(target_os = "android")]
mod platform;
pub mod ui;

pub use app::run;

/// Sent to the computer in the handshake.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The `GameActivity` loads this library and calls `android_main` on its own thread.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: gpui_android::AndroidApp) {
    // Without the app's private directory there is nowhere to keep the pairing.
    let Some(state_dir) = app.internal_data_path() else {
        log::error!("the activity has no internal data path");
        return;
    };
    pled_harness_i18n::set_language(app.config().language().as_deref().unwrap_or("en"));
    let phone = std::sync::Arc::new(platform::AndroidPhone(app.clone()));
    gpui_android::init(app);
    run(gpui_platform::application(), state_dir, phone);
}
