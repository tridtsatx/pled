//! Windows: embeds the Pled icon into `pled-installer.exe` (Explorer, the taskbar, the window and
//! the "Installed apps" entry show it), also when cross-compiling from Linux (llvm-rc). The same
//! resource script as `pled.exe` (see `crates/pled-harness/build.rs`). Other targets have none.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let rc = "../pled-harness/assets/icons/windows/pled.rc";
        println!("cargo:rerun-if-changed={rc}");
        println!("cargo:rerun-if-changed=../pled-harness/assets/icons/windows/pled.ico");
        match embed_resource::compile(rc, embed_resource::NONE) {
            embed_resource::CompilationResult::Ok
            | embed_resource::CompilationResult::NotWindows => {}
            other => eprintln!("pled icon not embedded: {other}"),
        }
    }
}
