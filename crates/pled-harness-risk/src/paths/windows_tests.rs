use std::path::{Path, PathBuf};

use super::*;

fn home() -> PathBuf {
    PathBuf::from(r"C:\Users\tester")
}

fn cwd() -> PathBuf {
    PathBuf::from(r"C:\Users\tester\proj")
}

fn key(raw: &str) -> String {
    resolve(raw, &cwd(), &home()).key
}

fn is_protected(raw: &str) -> bool {
    resolved(raw, &cwd(), &home()).catastrophic
}

#[test]
fn every_spelling_of_one_path_has_one_key() {
    for spelling in [
        r"C:\x\y",
        "C:/x/y",
        r"c:\X\Y",
        r"\\?\C:\x\y",
        r"\\?\c:\x\y",
        "/c/x/y",
        "/C/x/y",
        r"C:\x\.\y",
        r"C:\x\z\..\y",
        r"C:\x\\y\",
        r"\x\y",
    ] {
        assert_eq!(key(spelling), r"c:\x\y", "{spelling}");
    }
}

#[test]
fn a_single_letter_first_component_is_a_msys_drive() {
    assert_eq!(key("/x/y"), r"x:\y");
    assert_eq!(key("/xx/y"), r"c:\xx\y");
}

#[test]
fn relative_paths_resolve_against_the_working_directory() {
    assert_eq!(key("a/b"), r"c:\users\tester\proj\a\b");
    assert_eq!(key(r"..\a"), r"c:\users\tester\a");
    assert_eq!(key(r"..\..\.."), r"c:\");
    assert_eq!(key(r"..\..\..\..\.."), r"c:\");
    assert_eq!(key("."), r"c:\users\tester\proj");
    // The case of the spelling is kept for messages.
    assert_eq!(
        resolve("Build/Out", &cwd(), &home()).shown,
        r"C:\Users\tester\proj\Build\Out"
    );
    // No working directory: stays relative.
    assert_eq!(resolve("a/../b", Path::new(""), &home()).key, "b");
}

#[test]
fn unc_shares_and_devices() {
    assert_eq!(key(r"\\Server\Share\a\..\b"), r"\\server\share\b");
    assert_eq!(key(r"\\?\UNC\Server\Share\b"), r"\\server\share\b");
    assert!(is_protected(r"\\server\share"));
    assert!(is_protected(r"\\server"));
    assert!(is_protected(r"\\server\share\.."));
    assert!(!is_protected(r"\\server\share\dir"));
    for device in [
        r"\\.\PhysicalDrive0",
        r"\\.\C:",
        r"\\?\Volume{12345678-1234-1234-1234-123456789012}\x",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1",
    ] {
        assert!(is_protected(device), "{device}");
    }
}

#[test]
fn well_known_variables_expand_case_insensitively() {
    let expand_home = |raw: &str| expand(raw, &home());
    for (raw, want) in [
        ("%USERPROFILE%", r"C:\Users\tester"),
        ("%userprofile%\\x", r"C:\Users\tester\x"),
        ("$env:USERPROFILE", r"C:\Users\tester"),
        ("$ENV:UserProfile\\x", r"C:\Users\tester\x"),
        (
            "${env:APPDATA}\\Pled",
            r"C:\Users\tester\AppData\Roaming\Pled",
        ),
        ("$LOCALAPPDATA/Pled", r"C:\Users\tester\AppData\Local/Pled"),
        ("%TEMP%", r"C:\Users\tester\AppData\Local\Temp"),
        ("$HOME", r"C:\Users\tester"),
        ("${HOME}/x", r"C:\Users\tester/x"),
        ("~", r"C:\Users\tester"),
        ("~/x", r"C:\Users\tester\x"),
        (r"~\x", r"C:\Users\tester\x"),
        ("%SystemRoot%\\System32", r"C:\Windows\System32"),
        ("%ProgramFiles(x86)%", r"C:\Program Files (x86)"),
        ("%PROGRAMDATA%", r"C:\ProgramData"),
        // Unknown names stay: the target is computed.
        ("%FOO%", "%FOO%"),
        ("$FOO", "$FOO"),
        ("$env:FOO", "$env:FOO"),
        ("100%", "100%"),
        ("a$", "a$"),
        ("$", "$"),
        ("%%", "%%"),
    ] {
        assert_eq!(expand_home(raw), want, "{raw}");
    }
    // Without a profile directory the profile variables stay too.
    assert_eq!(expand("%APPDATA%", Path::new("")), "%APPDATA%");
    assert_eq!(expand("%SystemRoot%", Path::new("")), r"C:\Windows");
}

#[test]
fn registry_paths_are_not_relative_directories() {
    assert_eq!(registry_path_hive(r"HKLM:\Software\X"), Some(Hive::Machine));
    assert_eq!(registry_path_hive("hkcr:"), Some(Hive::Machine));
    assert_eq!(
        registry_path_hive(r"Registry::HKEY_LOCAL_MACHINE\X"),
        Some(Hive::Machine)
    );
    assert_eq!(registry_path_hive(r"HKCU:\Software"), Some(Hive::User));
    assert_eq!(
        registry_path_hive(r"Registry::HKEY_CURRENT_USER\X"),
        Some(Hive::User)
    );
    // A directory called like a hive is only a directory.
    assert_eq!(registry_path_hive(r"hklm\Software"), None);
    assert_eq!(registry_path_hive(r"C:\hklm:x"), None);
    assert_eq!(key(r"HKLM:\Software\X"), r"hklm:\software\x");
    assert!(is_protected(r"HKLM:\Software\X"));
    assert!(!is_protected(r"HKCU:\Software\X"));
    assert!(!is_protected(r"hklm\Software\X"));
}

#[test]
fn protected_places() {
    for raw in [
        r"C:\",
        "c:",
        "/c",
        r"C:\Windows",
        r"C:\WINDOWS\system32\drivers",
        r"D:\Windows\x",
        r"C:\Program Files",
        r"C:\Program Files\App\x",
        r"C:\Program Files (x86)\App",
        r"C:\ProgramData\Vendor",
        r"C:\Users",
        r"C:\Users\tester",
        r"C:\Users\tester\.ssh\id_rsa",
        r"C:\Users\tester\.gnupg",
        r"C:\Users\tester\.aws",
        r"C:\Users\tester\Documents",
        r"C:\Users\tester\Desktop",
        r"C:\Users\tester\.config",
        r"C:\Users\tester\.local\share",
        r"C:\Users\tester\AppData",
        r"C:\Users\tester\AppData\Roaming",
        r"C:\Users\tester\AppData\Local",
        r"C:\Users\tester\AppData\Roaming\Pled",
        r"C:\Users\tester\AppData\Roaming\Pled\providers.toml",
        r"C:\Users\tester\AppData\Roaming\Pled\sub\deep",
        r"C:\Users\tester\AppData\Local\Pled\auth.json",
        r"C:\Users\tester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
        r"C:\Users\tester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\a.lnk",
        r"C:\Users\tester\Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1",
        r"C:\Users\tester\Documents\PowerShell\profile.ps1",
        r"C:\Users\tester\.bashrc",
        r"C:\Users\tester\proj\.env",
        r"C:\Users\tester\proj\id_rsa",
        r"C:\Users\tester\proj\tls.pem",
    ] {
        assert!(is_protected(raw), "{raw}");
    }
    for raw in [
        r"C:\Users\tester\proj",
        r"C:\Users\tester\proj\build",
        r"C:\Users\tester\other",
        r"C:\Users\tester\Documents\notes.txt",
        r"C:\Users\tester\AppData\Roaming\Other",
        r"C:\Users\tester\AppData\Roaming\Pledge",
        r"C:\Users\tester\AppData\Local\Temp",
        r"C:\Users\other",
        r"C:\Windows\Temp",
        r"C:\Windows\Temp\x",
        r"C:\WindowsX",
        r"C:\Program Filesystem",
        r"C:\data",
        r"D:\data",
        r"C:\Users\tester\proj\.environment",
        "build",
    ] {
        assert!(!is_protected(raw), "{raw}");
    }
}

#[test]
fn the_ladder_facts_of_a_target() {
    let target = resolved("build/*.o", &cwd(), &home());
    let glob = target.glob.expect("a glob");
    assert!(glob.bounded && !glob.protected_contents);
    assert!(
        resolved(r"C:\Windows\*", &cwd(), &home())
            .glob
            .is_some_and(|g| g.protected_contents)
    );
    assert!(
        resolved(r"C:\*", &cwd(), &home())
            .glob
            .is_some_and(|g| g.protected_contents)
    );
    assert!(
        resolved(r"D:\data\*", &cwd(), &home())
            .glob
            .is_some_and(|g| !g.bounded)
    );
    // The `?` of a verbatim prefix is no wildcard.
    assert!(resolved(r"\\?\C:\x", &cwd(), &home()).glob.is_none());
    assert!(resolved("a?", &cwd(), &home()).glob.is_some());

    assert!(resolved("a", &cwd(), &home()).inside_cwd);
    assert!(resolved(r"C:\Users\TESTER\PROJ\a", &cwd(), &home()).inside_cwd);
    assert!(!resolved(r"C:\Users\tester\proj2", &cwd(), &home()).inside_cwd);
    assert!(resolved(r"%TEMP%\x", &cwd(), &home()).temp);
    assert!(resolved(r"C:\Windows\Temp\x", &cwd(), &home()).temp);
    assert!(!resolved(r"C:\data", &cwd(), &home()).temp);
    assert!(resolved("%FOO%", &cwd(), &home()).computed);
    assert!(resolved("$x", &cwd(), &home()).computed);
    assert!(!resolved("%USERPROFILE%/x", &cwd(), &home()).computed);
}

#[test]
fn wsl_paths_are_the_drives_under_mnt() {
    assert_eq!(
        to_wsl(Path::new(r"C:\Users\tester")),
        PathBuf::from("/mnt/c/Users/tester")
    );
    assert_eq!(to_wsl(Path::new(r"D:\")), PathBuf::from("/mnt/d/"));
    assert_eq!(to_wsl(Path::new("/home/u")), PathBuf::from("/home/u"));
    assert_eq!(to_wsl(Path::new("")), PathBuf::from(""));
    for protected in [
        "/mnt/c",
        "/mnt/c/",
        "/mnt/d",
        "/mnt/c/Windows",
        "/mnt/c/windows/system32",
        "/mnt/c/Users",
        "/mnt/c/Users/tester",
        "/mnt/c/Users/tester/.ssh/x",
        "/mnt/c/Users/tester/AppData/Roaming/Pled/auth.json",
    ] {
        assert!(
            mnt_is_catastrophic(Path::new(protected), &home()),
            "{protected}"
        );
    }
    for fine in [
        "/mnt/c/Users/tester/proj",
        "/mnt/c/data",
        "/mnt/wsl",
        "/mnt/cc/Windows",
        "/mnt",
        "/etc",
        "/home/u",
    ] {
        assert!(!mnt_is_catastrophic(Path::new(fine), &home()), "{fine}");
    }
}
