use std::path::Path;

use super::*;

#[test]
fn path_entry_goes_in_front_once() {
    let dir = r"C:\Users\a\AppData\Local\Programs\Pled";
    assert_eq!(with_entry("", dir).as_deref(), Some(dir));
    assert_eq!(
        with_entry(r"%USERPROFILE%\bin;C:\x", dir),
        Some(format!(r"{dir};%USERPROFILE%\bin;C:\x"))
    );
    // Already there, in any case and with a trailing backslash.
    let present = r"C:\x;c:\users\A\appdata\local\programs\pled\";
    assert_eq!(with_entry(present, dir), None);
}

#[test]
fn path_entry_comes_out_and_the_rest_stays_as_written() {
    let dir = r"C:\P\Pled";
    assert_eq!(
        without_entry(r"C:\P\Pled;C:\x;;%A%\b;", dir).as_deref(),
        Some(r"C:\x;;%A%\b;")
    );
    assert_eq!(
        without_entry(r"C:\x;c:\p\pled\", dir).as_deref(),
        Some(r"C:\x")
    );
    assert_eq!(without_entry(r"C:\x;C:\P\Pled2", dir), None);
    assert_eq!(without_entry("", dir), None);
}

#[test]
fn an_install_then_an_uninstall_gives_the_path_back() {
    let dir = r"C:\P\Pled";
    for before in ["", r"C:\x", r"C:\x;;%A%\b;"] {
        let added = with_entry(before, dir).unwrap();
        assert_eq!(without_entry(&added, dir).as_deref(), Some(before));
    }
}

#[test]
fn the_installed_apps_entry_runs_the_exe_to_uninstall() {
    let exe = Path::new("C:/P/Pled/pled.exe");
    let values = uninstall_values(exe, "1.2.0", 12_345);
    let get = |name: &str| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(get("DisplayName"), Some(Value::Text("Pled Harness".into())));
    assert_eq!(get("DisplayVersion"), Some(Value::Text("1.2.0".into())));
    assert_eq!(
        get("InstallLocation"),
        Some(Value::Text("C:/P/Pled".into()))
    );
    assert_eq!(
        get("DisplayIcon"),
        Some(Value::Text("C:/P/Pled/pled.exe,0".into()))
    );
    assert_eq!(
        get("UninstallString"),
        Some(Value::Text(
            "\"C:/P/Pled/pled.exe\" windows-integration uninstall".into()
        ))
    );
    assert_eq!(get("NoModify"), Some(Value::Number(1)));
    assert_eq!(get("NoRepair"), Some(Value::Number(1)));
    assert_eq!(get("EstimatedSize"), Some(Value::Number(12_345)));
}

#[test]
fn links_open_through_the_exe() {
    assert_eq!(
        url_command(Path::new("C:/P/pled.exe")),
        "\"C:/P/pled.exe\" open-url \"%1\""
    );
}

#[test]
fn sizes_round_up_to_kib() {
    assert_eq!(size_kib(0), 0);
    assert_eq!(size_kib(1), 1);
    assert_eq!(size_kib(2048), 2);
    assert_eq!(size_kib(u64::MAX), u32::MAX);
}

#[test]
fn leftover_downloads_are_recognised() {
    assert!(is_leftover_download(".pled-install-1a2b.exe"));
    assert!(is_leftover_download(".pled-update-xyz.exe"));
    assert!(!is_leftover_download("pled.exe"));
    assert!(!is_leftover_download("notes.txt"));
}

#[test]
fn the_cleanup_waits_for_the_uninstaller_and_quotes_paths() {
    let script = cleanup_script(
        &[42, 7],
        &[
            Path::new("C:/it's/pled.exe"),
            Path::new("C:/it's/pled.exe.old"),
        ],
        Path::new("C:/it's"),
    );
    assert!(
        script.starts_with(
            "Wait-Process -Id 42 -ErrorAction SilentlyContinue; \
             Wait-Process -Id 7 -ErrorAction SilentlyContinue; Remove-Item"
        ),
        "{script}"
    );
    assert!(
        script.contains("Remove-Item -LiteralPath 'C:/it''s/pled.exe' -Force"),
        "{script}"
    );
    assert!(script.contains("'C:/it''s/pled.exe.old'"), "{script}");
    // The dir goes only when empty: no -Recurse anywhere.
    assert!(!script.contains("Recurse"), "{script}");
    assert!(
        script.contains("Get-ChildItem -LiteralPath 'C:/it''s' -Force"),
        "{script}"
    );
    // ConstrainedLanguage: cmdlets only, no .NET method calls.
    assert!(!script.contains("::"), "{script}");
}

#[test]
fn the_recorded_version_is_rewritten_only_when_it_differs() {
    assert!(display_version_is_stale(Some("1.1.0"), "1.2.0"));
    assert!(!display_version_is_stale(Some("1.2.0"), "1.2.0"));
    // Never installed through windows-integration: no entry is created at start.
    assert!(!display_version_is_stale(None, "1.2.0"));
}
