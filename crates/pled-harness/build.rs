//! Windows: embeds the app icon into `pled.exe` (the GUI's executable; the library cannot add
//! link arguments to another crate's binary), also when cross-compiling from Linux (llvm-rc).
//! PerMonitorV2 DPI awareness comes from the gpui platform manifest, which gpui embeds itself.
//! Other targets have no resources.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The target, not the host: a Windows build cross-compiled from Linux needs the icon too.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources();
    }
}

/// The `.ico` is the first icon resource of the executable: what Explorer, the taskbar and the
/// window class show. A missing resource compiler only costs the icon, never the build.
fn windows_resources() {
    let dir = "assets/icons/windows";
    println!("cargo:rerun-if-changed={dir}/pled.rc");
    println!("cargo:rerun-if-changed={dir}/pled.ico");
    match embed_resource::compile(format!("{dir}/pled.rc"), embed_resource::NONE) {
        embed_resource::CompilationResult::Ok | embed_resource::CompilationResult::NotWindows => {}
        other => eprintln!("pled icon not embedded: {other}"),
    }
}
