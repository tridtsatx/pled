use std::path::{Path, PathBuf};

use super::{by_layout, by_location};
use crate::Platform;

fn parts(word: &str) -> Vec<&str> {
    word.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

#[test]
fn default_layouts_are_secret_by_layout() {
    for word in [
        "~/.config/pled/providers.toml",
        "$XDG_CONFIG_HOME/pled/providers.toml",
        "/home/u/.config/pled/providers.toml",
        "~/.pled/providers.toml",
        "~/.local/state/pled/auth.json",
        "~/.pled/state/auth.json",
        "./pled/auth.json",
        "~/.local/state/pled/remote/host.key",
        "~/.local/state/pled/remote/devices.json",
        "~/.pled/state/remote/host.key",
        "~/.pled/state/remote/devices.json",
        "~/.local/state/pled/remotes/vps/remote-device.json",
        "~/.pled/state/remotes/home/remote-device.json",
    ] {
        assert!(by_layout(&parts(word)), "{word}");
    }
    for word in [
        "~/.config/pled/config.toml",
        "~/.config/pled/keybindings.toml",
        "providers.toml",
        "crates/pled-harness-auth/auth.json",
        "~/.config/other/providers.toml",
    ] {
        assert!(!by_layout(&parts(word)), "{word}");
    }
}

#[test]
fn the_daemons_own_files_are_secret_wherever_they_live() {
    let home = Path::new("/home/u");
    let files = [
        PathBuf::from("/srv/pled-home/providers.toml"),
        PathBuf::from("/home/u/custom/state/auth.json"),
    ];
    for word in [
        "/srv/pled-home/providers.toml",
        "/srv/pled-home/./x/../providers.toml",
        "~/custom/state/auth.json",
        "$HOME/custom/state/auth.json",
    ] {
        assert!(by_location(Platform::Unix, word, &files, home), "{word}");
    }
    for word in [
        "/srv/pled-home/config.toml",
        // No working directory to resolve a relative word against.
        "providers.toml",
    ] {
        assert!(!by_location(Platform::Unix, word, &files, home), "{word}");
    }
    assert!(!by_location(
        Platform::Unix,
        "/srv/pled-home/providers.toml",
        &[],
        home
    ));
}

#[test]
fn an_attachment_never_unlocks_own_secrets_or_proc() {
    for word in [
        "/home/u/.config/pled/providers.toml",
        "~/.pled/state/auth.json",
        "/proc/self/environ",
        "/proc/1/mem",
        "/proc/self/root/etc/shadow",
        "/proc",
    ] {
        assert!(
            super::is_never_attachable_on(Platform::Unix, word),
            "{word}"
        );
        assert!(super::is_never_attachable_on(Platform::Wsl, word), "{word}");
    }
    // Any other secret the user hands over on purpose stays attachable.
    for word in [
        "/home/u/.env",
        "/home/u/.ssh/id_rsa",
        "/home/u/.config/pled/config.toml",
        "/home/u/proc/notes.txt",
        "proc/notes.txt",
        "/procs/x",
    ] {
        assert!(
            !super::is_never_attachable_on(Platform::Unix, word),
            "{word}"
        );
    }
}

#[test]
fn windows_hives_and_own_secrets_are_never_attachable() {
    for word in [
        r"C:\Windows\System32\config\SAM",
        r"c:/windows/system32/config/system",
        r"D:\Windows\NTDS\ntds.dit",
        r"C:\Users\u\AppData\Roaming\Pled\providers.toml",
    ] {
        assert!(
            super::is_never_attachable_on(Platform::Windows, word),
            "{word}"
        );
    }
    assert!(!super::is_never_attachable_on(
        Platform::Windows,
        r"C:\Users\u\.env"
    ));
    // `/proc` is not a Windows path.
    assert!(!super::is_never_attachable_on(
        Platform::Windows,
        "/proc/self/environ"
    ));
}

#[test]
fn registered_files_count_as_protected_reads() {
    // A path no other test classifies: the registry is process-wide.
    super::register([
        PathBuf::from("/pled-own-secrets-test/home/providers.toml"),
        PathBuf::from("/pled-own-secrets-test/state/remote/host.key"),
        PathBuf::from("/pled-own-secrets-test/state/remote/devices.json"),
    ]);
    super::register_remotes_dir(PathBuf::from("/pled-own-secrets-test/state/remotes"));
    assert!(crate::is_protected_read(
        "/pled-own-secrets-test/home/providers.toml"
    ));
    assert!(crate::is_never_attachable_on(
        Platform::Unix,
        "/pled-own-secrets-test/state/remote/host.key"
    ));
    assert!(crate::is_never_attachable_on(
        Platform::Unix,
        "/pled-own-secrets-test/state/remote/devices.json"
    ));
    assert!(crate::is_never_attachable_on(
        Platform::Unix,
        "/pled-own-secrets-test/state/remotes/vps/remote-device.json"
    ));
    assert!(!crate::is_never_attachable_on(
        Platform::Unix,
        "/pled-own-secrets-test/state/remotes/vps/notes.txt"
    ));
    assert!(!crate::is_protected_read(
        "/pled-own-secrets-test/home/config.toml"
    ));
}

#[test]
fn windows_layouts_are_secret_whatever_the_case_or_separator() {
    let words = [
        r"%APPDATA%\Pled\providers.toml",
        r"%LOCALAPPDATA%\Pled\auth.json",
        r"$env:APPDATA\Pled\providers.toml",
        r"C:\Users\u\AppData\Roaming\Pled\providers.toml",
        r"c:/users/u/appdata/local/PLED/AUTH.JSON",
        r"\\?\C:\Users\u\AppData\Roaming\Pled\providers.toml",
        r"C:\Users\u\.pled\state\auth.json",
    ];
    for word in words {
        assert!(
            crate::is_protected_read_on(Platform::Windows, word),
            "{word}"
        );
    }
    for word in [
        r"%APPDATA%\Pled\config.toml",
        r"C:\Users\u\AppData\Roaming\Other\providers.toml",
        r"C:\Users\u\proj\providers.toml",
    ] {
        assert!(
            !crate::is_protected_read_on(Platform::Windows, word),
            "{word}"
        );
    }
    // Unix reads `\` as part of a name.
    assert!(!crate::is_protected_read_on(Platform::Unix, words[0]));
}

#[test]
fn windows_registered_files_match_by_key() {
    let home = Path::new(r"C:\Users\u");
    let files = [
        PathBuf::from(r"D:\pled-home\providers.toml"),
        PathBuf::from(r"C:\Users\u\custom\auth.json"),
    ];
    for word in [
        r"D:\pled-home\providers.toml",
        "d:/PLED-HOME/./x/../providers.toml",
        "/d/pled-home/providers.toml",
        r"\\?\D:\pled-home\providers.toml",
        r"~\custom\auth.json",
        "$HOME/custom/auth.json",
        r"%USERPROFILE%\custom\auth.json",
    ] {
        assert!(by_location(Platform::Windows, word, &files, home), "{word}");
    }
    for word in [
        r"D:\pled-home\config.toml",
        "providers.toml",
        r"E:\pled-home\providers.toml",
    ] {
        assert!(
            !by_location(Platform::Windows, word, &files, home),
            "{word}"
        );
    }
}
