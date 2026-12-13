//! Real per-user registrations. Run only in a disposable Windows profile.

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use std::{fs, thread};

use anyhow::{Result, ensure};
use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_BACKUP_SEMANTICS};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{HSTRING, Interface};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, RegType};
use winreg::{RegKey, RegValue};

const URL: &str = r"Software\Classes\pled";
const OPEN: &str = r"shell\open\command";
const APP: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PledHarness";

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn assert_unregistered(shortcut: &Path) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for key in [APP, URL] {
        assert!(
            optional(hkcu.open_subkey(key)).unwrap().is_none(),
            "HKCU\\{key} exists"
        );
    }
    assert!(
        optional(fs::symlink_metadata(shortcut)).unwrap().is_none(),
        "{} exists",
        shortcut.display()
    );
}

// Uninstall deletes a task by name alone. A failed schtasks /Query /TN is not proof of absence.
fn assert_no_task(root: &Path) {
    let ps = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let probe = super::command(&ps, root)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-ScheduledTask -ErrorAction Stop | Where-Object TaskName -EQ 'Pled Harness'",
        ])
        .output()
        .unwrap();
    assert!(
        probe.status.success() && probe.stdout.is_empty() && probe.stderr.is_empty(),
        "Pled Harness task present or Task Scheduler query failed: {probe:?}"
    );
}

fn shortcut_target(path: &Path) -> windows::core::Result<PathBuf> {
    // SAFETY: release both interfaces before leaving this thread's COM apartment. Never launch the link.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(path), STGM_READ)?;
            let mut buf = vec![0u16; 32768];
            link.GetPath(&mut buf, Default::default(), Default::default())?;
            let end = buf.iter().position(|&unit| unit == 0).unwrap_or(buf.len());
            Ok(OsString::from_wide(&buf[..end]).into())
        })();
        CoUninitialize();
        result
    }
}

pub(super) struct Guard {
    _serial: MutexGuard<'static, ()>,
    env: RegKey,
    original: Option<RegValue<'static>>,
    installed_path: String,
    shortcut: PathBuf,
    exe: PathBuf,
}

pub(super) fn guard(root: &Path) -> Guard {
    static SERIAL: Mutex<()> = Mutex::new(());
    let serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: copy the known-folder string before freeing the shell's allocation.
    let shortcut = unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).unwrap();
        let programs = raw.to_hstring();
        CoTaskMemFree(Some(raw.0 as *const _));
        PathBuf::from(programs.to_os_string()).join("Pled Harness.lnk")
    };
    assert_unregistered(&shortcut);
    assert_no_task(root);
    let env = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_READ | KEY_SET_VALUE)
        .unwrap();
    let original = optional(env.get_raw_value("Path")).unwrap();
    let bin = root.join("bin");
    let mut installed_path = bin.to_str().unwrap().to_owned();
    assert!(!installed_path.contains([';', '%']));
    if let Some(raw) = &original {
        assert!(matches!(
            raw.vtype,
            RegType::REG_SZ | RegType::REG_EXPAND_SZ
        ));
        let current: String = env.get_value("Path").unwrap();
        assert!(!current.split(';').any(|p| {
            p.trim_end_matches(['\\', '/'])
                .eq_ignore_ascii_case(&installed_path)
        }));
        if !current.is_empty() {
            installed_path.push(';');
            installed_path.push_str(&current);
        }
    }
    Guard {
        _serial: serial,
        env,
        original,
        installed_path,
        shortcut,
        exe: bin.join("pled.exe"),
    }
}

impl Guard {
    fn original_path(&self) -> io::Result<bool> {
        let now = optional(self.env.get_raw_value("Path"))?;
        Ok(match (&self.original, now) {
            (None, None) => true,
            (Some(old), Some(new)) => old.vtype == new.vtype && old.bytes == new.bytes,
            _ => false,
        })
    }

    fn restore_path(&self) -> Result<()> {
        if self.original_path()? {
            return Ok(());
        }
        match &self.original {
            Some(path) => self.env.set_raw_value("Path", path)?,
            None => self.env.delete_value("Path")?,
        }
        let name = HSTRING::from("Environment");
        // SAFETY: Explorer may have seen the install broadcast. The string outlives the bounded send.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(name.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                5000,
                None,
            );
        }
        Ok(())
    }

    fn remove_key(&self, root: &str, subkey: &str, name: &str) -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Some(key) = optional(hkcu.open_subkey(root))? {
            let command: String = key.open_subkey(subkey)?.get_value(name)?;
            ensure!(
                command.starts_with(&format!("\"{}\" ", self.exe.display())),
                "foreign HKCU\\{root}"
            );
            hkcu.delete_subkey_all(root)?;
        }
        Ok(())
    }

    fn remove_shortcut(&self) -> Result<()> {
        if optional(fs::symlink_metadata(&self.shortcut))?.is_some() {
            ensure!(
                shortcut_target(&self.shortcut)? == self.exe,
                "foreign shortcut"
            );
            fs::remove_file(&self.shortcut)?;
        }
        Ok(())
    }

    fn check_installed(&self) -> Result<()> {
        let exe = self.exe.display();
        assert!(
            self.env.get_value::<String, _>("Path")? == self.installed_path,
            "unexpected user PATH"
        );
        assert_eq!(shortcut_target(&self.shortcut)?, self.exe);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let url = hkcu.open_subkey(URL)?;
        assert_eq!(url.get_value::<String, _>("URL Protocol")?, "");
        assert_eq!(
            url.open_subkey(OPEN)?.get_value::<String, _>("")?,
            format!(r#""{exe}" open-url "%1""#)
        );
        let app = hkcu.open_subkey(APP)?;
        assert_eq!(app.get_value::<String, _>("DisplayName")?, "Pled Harness");
        // A staged release and the test runner can differ in git build metadata.
        let version: String = app.get_value("DisplayVersion")?;
        assert_eq!(version.split('+').next(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(
            app.get_value::<String, _>("InstallLocation")?,
            self.exe.parent().unwrap().to_str().unwrap()
        );
        assert_eq!(
            app.get_value::<String, _>("UninstallString")?,
            format!(r#""{exe}" windows-integration uninstall"#)
        );
        Ok(())
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut failed = false;
        for result in [
            self.restore_path(),
            self.remove_shortcut(),
            self.remove_key(URL, OPEN, ""),
            self.remove_key(APP, "", "UninstallString"),
        ] {
            if let Err(err) = result {
                eprintln!("Windows registration cleanup failed: {err:#}");
                failed = true;
            }
        }
        assert!(
            !failed || thread::panicking(),
            "Windows registration cleanup failed"
        );
    }
}

pub(super) fn wait_removed(exe: &Path) {
    // Cleanup deletes the exe *before* inspecting bin. Its cwd locks TEMP (the test root)
    // against deletion until PowerShell exits. Probe for delete access without deleting it.
    let root = exe.parent().unwrap().parent().unwrap();
    let mut probe = fs::OpenOptions::new();
    probe
        .access_mode(DELETE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
    let start = Instant::now();
    loop {
        if !exe.try_exists().unwrap() {
            match probe.open(root) {
                Ok(_) => return,
                Err(err) if err.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => {}
                Err(err) => panic!("checking cleanup cwd: {err}"),
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "cleanup unfinished for {}",
            exe.display()
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "changes HKCU and Start; run only in a disposable Windows profile"]
fn install_and_uninstall_preserve_shared_files_and_purge_only_harness_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = guard(root);
    let bin = root.join("bin");
    let ours = [
        "roaming/Pled/config.toml",
        "local/Pled/data/pled.db",
        "local/Pled/state/auth.json",
    ];
    let keep = [
        "roaming/Pled/settings.json",
        "local/Pled/data/notes.txt",
        "home/config.toml",
        "home/data/pled.db",
        "roaming/config.toml",
        "local/state/auth.json",
        "outside/marker",
    ];
    for name in ours.iter().chain(&keep) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, "# original")?;
    }
    // A directory junction needs no symlink privilege. The purge must not walk it.
    fs::create_dir_all(root.join("local/Pled/cache"))?;
    let junction = super::command(Path::new("cmd.exe"), root)
        .args([
            "/d",
            "/c",
            "mklink",
            "/J",
            r"local\Pled\cache\mcp",
            "outside",
        ])
        .output()?;
    assert!(junction.status.success(), "{junction:?}");
    let marker = root.join("local/Pled/cache/mcp/marker");
    assert_eq!(fs::read_to_string(&marker)?, "# original");
    for purge in [false, true] {
        fs::create_dir(&bin)?;
        fs::copy(super::pled_exe(), &state.exe)?;
        let installed = super::command(&state.exe, root)
            .args(["windows-integration", "install", "--dir"])
            .arg(&bin)
            .output()?;
        assert!(installed.status.success(), "{installed:?}");
        state.check_installed()?;
        let neighbor = bin.join("my file.txt");
        if purge {
            fs::write(&neighbor, "keep")?;
        }
        assert_no_task(root);
        let removed = super::command(&state.exe, root)
            .args(["windows-integration", "uninstall"])
            .args(purge.then_some("--purge"))
            .output()?;
        assert!(removed.status.success(), "{removed:?}");
        wait_removed(&state.exe);
        assert_unregistered(&state.shortcut);
        assert!(
            state.original_path()?
                || (state.original.is_none()
                    && state.env.get_value::<String, _>("Path")?.is_empty()),
            "uninstall changed the previous user PATH"
        );
        if purge {
            assert_eq!(fs::read_to_string(&marker)?, "# original");
            assert_eq!(fs::read_to_string(&neighbor)?, "keep");
        } else {
            assert!(
                !bin.try_exists()?,
                "cleanup left the empty install directory"
            );
        }
        for name in ours.iter().chain(&keep) {
            let path = root.join(name);
            if purge && ours.contains(name) {
                assert!(!path.try_exists()?, "purge left {name}");
            } else {
                assert_eq!(fs::read_to_string(path)?, "# original", "{name}");
            }
        }
    }
    Ok(())
}
