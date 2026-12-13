//! Embeds every `locales/<lang>/<area>.ftl` into the binary. A new language directory or a
//!
//! Build scripts report a broken checkout by panicking, which is how cargo expects them to fail.
//! new area file is picked up without touching Rust code, so parallel work on different
//! areas never edits a shared list.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let root =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir")).join("locales");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut langs: Vec<_> = fs::read_dir(&root)
        .expect("locales dir")
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    langs.sort_by_key(|e| e.file_name());
    let mut out = String::from("pub static LANGUAGES: &[(&str, &[(&str, &str)])] = &[\n");
    for lang in langs {
        let code = lang.file_name().to_string_lossy().into_owned();
        println!("cargo:rerun-if-changed={}", lang.path().display());
        let mut files: Vec<_> = fs::read_dir(lang.path())
            .expect("language dir")
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "ftl"))
            .collect();
        files.sort_by_key(|e| e.file_name());
        let _ = writeln!(out, "    ({code:?}, &[");
        for file in files {
            let path = file.path();
            println!("cargo:rerun-if-changed={}", path.display());
            let area = path
                .file_stem()
                .expect("stem")
                .to_string_lossy()
                .into_owned();
            let _ = writeln!(
                out,
                "        ({area:?}, include_str!({:?})),",
                path.display().to_string()
            );
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    let dest = PathBuf::from(env::var_os("OUT_DIR").expect("out dir")).join("embedded.rs");
    fs::write(dest, out).expect("write embedded.rs");
}
