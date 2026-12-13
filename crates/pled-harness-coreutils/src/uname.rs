//! `uname [-a] [-s] [-n] [-r] [-v] [-m] [-p] [-i] [-o]`.
//!
//! On Unix the real `uname(2)` data. On Windows the shell-compatible identity of Git Bash:
//! `-s` is `MINGW64_NT-<major>.<minor>-<build>` (the NT version, from `RtlGetVersion`),
//! `-r` the NT version `major.minor.build`, `-v` `#1`, `-o` `Msys`, `-n` the computer name.
//! `-m` is the CPU architecture (`x86_64`, `aarch64`, ...); `-p` and `-i` are `unknown`
//! and left out of `-a`, as GNU does when it cannot tell.

use std::path::Path;

use crate::args::{Flag, parse, sw};
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "uname_tests.rs"]
mod uname_tests;

struct Info {
    sysname: String,
    nodename: String,
    release: String,
    version: String,
    machine: String,
    os: String,
}

/// `MINGW64_NT-<major>.<minor>-<build>`, the kernel name Git Bash reports on Windows.
#[cfg(any(windows, test))]
pub(crate) fn windows_sysname(major: u32, minor: u32, build: u32) -> String {
    format!("MINGW64_NT-{major}.{minor}-{build}")
}

#[cfg(windows)]
fn machine() -> String {
    match std::env::consts::ARCH {
        "x86" => "i686".to_string(),
        other => other.to_string(),
    }
}

#[cfg(unix)]
fn info() -> Option<Info> {
    // SAFETY: `uname` fills the zeroed struct it is given; every field is NUL-terminated.
    let raw = unsafe {
        let mut raw: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut raw) != 0 {
            return None;
        }
        raw
    };
    let text = |field: &[libc::c_char]| {
        // SAFETY: the field is a NUL-terminated array inside `raw`.
        unsafe { std::ffi::CStr::from_ptr(field.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    };
    let sysname = text(&raw.sysname);
    let os = match sysname.as_str() {
        "Linux" => "GNU/Linux".to_string(),
        other => other.to_string(),
    };
    Some(Info {
        nodename: text(&raw.nodename),
        release: text(&raw.release),
        version: text(&raw.version),
        machine: text(&raw.machine),
        sysname,
        os,
    })
}

/// `RtlGetVersion` is the only version call a compatibility manifest cannot lie to.
#[cfg(windows)]
fn nt_version() -> Option<(u32, u32, u32)> {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a zeroed OSVERSIONINFOW with its size field set, which is all
    // `RtlGetVersion` writes into.
    let status = unsafe { RtlGetVersion(&mut info) };
    (status == 0).then_some((info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber))
}

#[cfg(windows)]
fn info() -> Option<Info> {
    let (major, minor, build) = nt_version()?;
    Some(Info {
        sysname: windows_sysname(major, minor, build),
        nodename: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "localhost".to_string()),
        release: format!("{major}.{minor}.{build}"),
        version: "#1".to_string(),
        machine: machine(),
        os: "Msys".to_string(),
    })
}

#[cfg(not(any(unix, windows)))]
fn info() -> Option<Info> {
    None
}

pub fn uname(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("a", 'a', "all"),
        sw("s", 's', "kernel-name"),
        sw("n", 'n', "nodename"),
        sw("r", 'r', "kernel-release"),
        sw("v", 'v', "kernel-version"),
        sw("m", 'm', "machine"),
        sw("p", 'p', "processor"),
        sw("i", 'i', "hardware-platform"),
        sw("o", 'o', "operating-system"),
    ];
    let p = parse(args, SPEC, false)?;
    if let Some(extra) = p.operands.first() {
        return Err(UtilError::usage(format!("extra operand '{extra}'")));
    }
    let info = info().ok_or_else(|| UtilError::failed("cannot get system name"))?;
    let all = p.has("a");
    let mut fields: Vec<&str> = Vec::new();
    // `-a` skips `-p` and `-i` (unknown); naming them asks for the word `unknown`.
    for (id, text, in_all) in [
        ("s", info.sysname.as_str(), true),
        ("n", info.nodename.as_str(), true),
        ("r", info.release.as_str(), true),
        ("v", info.version.as_str(), true),
        ("m", info.machine.as_str(), true),
        ("p", "unknown", false),
        ("i", "unknown", false),
        ("o", info.os.as_str(), true),
    ] {
        if p.has(id) || (all && in_all) {
            fields.push(text);
        }
    }
    if fields.is_empty() {
        fields.push(&info.sysname);
    }
    Ok(UtilOutput::ok(format!("{}\n", fields.join(" "))))
}
