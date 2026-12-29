//! The coarse system facts of a report: OS, kernel, distro, libc, display server, CPU
//! level and a fixed feature subset, cores, RAM. No hostnames, users, paths or addresses.

use pled_harness_telemetry_wire::System;

use crate::counters::cap_str;

/// Collects the facts; called once per report.
pub fn collect() -> System {
    let (libc, libc_version) = libc_facts();
    let (cpu_level, cpu_features) = cpu_facts();
    System {
        os: std::env::consts::OS.to_string(),
        kernel: cap_str(&kernel_release()),
        distro: distro_id(),
        libc,
        libc_version,
        display: display(
            std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()),
            std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()),
        )
        .to_string(),
        cpu_level,
        cpu_features,
        cores: std::thread::available_parallelism()
            .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
            .unwrap_or(1),
        // On Windows the exec layer reads no RAM yet (its `/proc` sampler is Linux-only),
        // so the telemetry crate asks the OS itself rather than reporting 0.
        ram_gib: machine_ram_bytes().map(ram_gib).unwrap_or(0),
    }
}

/// The display server the process can reach, as its environment says. The daemon
/// inherits the environment of the GUI or shell that spawned it.
pub fn display(wayland: bool, x11: bool) -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else if wayland {
        "wayland"
    } else if x11 {
        "x11"
    } else {
        "none"
    }
}

/// Bytes rounded to the nearest GiB.
pub fn ram_gib(bytes: u64) -> u32 {
    const GIB: u64 = 1 << 30;
    u32::try_from((bytes + GIB / 2) / GIB).unwrap_or(u32::MAX)
}

/// `ID` of an os-release file, lowercased (`ubuntu`, `void`).
pub fn parse_distro_id(os_release: &str) -> Option<String> {
    let value = os_release
        .lines()
        .find_map(|line| line.strip_prefix("ID="))?
        .trim()
        .trim_matches(['"', '\'']);
    let id: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (!id.is_empty()).then(|| cap_str(&id))
}

fn distro_id() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release")
        .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
        .ok()?;
    parse_distro_id(&text)
}

#[cfg(unix)]
fn kernel_release() -> String {
    // SAFETY: `uname` fills the zeroed struct it is given; `release` is NUL-terminated.
    unsafe {
        let mut info: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut info) != 0 {
            return String::new();
        }
        std::ffi::CStr::from_ptr(info.release.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(windows)]
fn kernel_release() -> String {
    windows_version()
}

#[cfg(not(any(unix, windows)))]
fn kernel_release() -> String {
    String::new()
}

/// `major.minor.build` of the NT kernel. `RtlGetVersion` is the only version call that
/// is not lied to by a compatibility manifest (`GetVersionExW` reports 6.2 without one).
#[cfg(windows)]
fn windows_version() -> String {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a zeroed OSVERSIONINFOW with its size field set, which is all
    // `RtlGetVersion` writes into.
    let status = unsafe { RtlGetVersion(&mut info) };
    if status != 0 {
        return String::new();
    }
    format!(
        "{}.{}.{}",
        info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
    )
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn libc_facts() -> (String, Option<String>) {
    // SAFETY: returns a pointer to a static NUL-terminated string.
    let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }
        .to_string_lossy()
        .into_owned();
    ("glibc".to_string(), Some(cap_str(&version)))
}

#[cfg(all(target_os = "linux", target_env = "musl"))]
fn libc_facts() -> (String, Option<String>) {
    use std::io::{BufReader, Read};

    // Report the system package where available, not a guess based on the static binary.
    let version = std::fs::File::open("/lib/apk/db/installed")
        .ok()
        .and_then(|file| musl_version(BufReader::new(file.take(8 << 20))));
    ("musl".to_string(), version)
}

#[cfg(any(test, all(target_os = "linux", target_env = "musl")))]
pub(crate) fn musl_version(mut db: impl std::io::BufRead) -> Option<String> {
    let mut line = String::new();
    let mut musl = false;
    while db.read_line(&mut line).ok()? != 0 {
        let field = line.trim_end();
        if field.is_empty() || field.starts_with("P:") {
            musl = field == "P:musl";
        } else if musl && let Some(package) = field.strip_prefix("V:") {
            let version = package.split('-').next()?;
            return (version.split('.').count() == 3
                && version.split('.').all(|part| part.parse::<u16>().is_ok()))
            .then(|| cap_str(version));
        }
        line.clear();
    }
    None
}

#[cfg(target_os = "macos")]
fn libc_facts() -> (String, Option<String>) {
    ("macos".to_string(), None)
}

#[cfg(not(any(
    all(target_os = "linux", target_env = "gnu"),
    all(target_os = "linux", target_env = "musl"),
    target_os = "macos"
)))]
fn libc_facts() -> (String, Option<String>) {
    ("other".to_string(), None)
}

/// The x86-64 microarchitecture level from the feature flags the levels are defined by.
#[cfg(target_arch = "x86_64")]
fn cpu_facts() -> (String, Vec<String>) {
    let v2 = is_x86_feature_detected!("sse3")
        && is_x86_feature_detected!("ssse3")
        && is_x86_feature_detected!("sse4.1")
        && is_x86_feature_detected!("sse4.2")
        && is_x86_feature_detected!("popcnt")
        && is_x86_feature_detected!("cmpxchg16b");
    let v3 = v2
        && is_x86_feature_detected!("avx")
        && is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe")
        && is_x86_feature_detected!("xsave");
    let v4 = v3
        && is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512cd")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512vl");
    let level = match (v4, v3, v2) {
        (true, ..) => "x86-64-v4",
        (_, true, _) => "x86-64-v3",
        (_, _, true) => "x86-64-v2",
        _ => "x86-64",
    };
    let features = [
        ("sse4.2", is_x86_feature_detected!("sse4.2")),
        ("avx", is_x86_feature_detected!("avx")),
        ("avx2", is_x86_feature_detected!("avx2")),
        ("bmi2", is_x86_feature_detected!("bmi2")),
        ("fma", is_x86_feature_detected!("fma")),
        ("avx512f", is_x86_feature_detected!("avx512f")),
        ("avx512bw", is_x86_feature_detected!("avx512bw")),
        ("avx512vl", is_x86_feature_detected!("avx512vl")),
    ]
    .into_iter()
    .filter(|&(_, on)| on)
    .map(|(name, _)| name.to_string())
    .collect();
    (level.to_string(), features)
}

#[cfg(target_arch = "aarch64")]
fn cpu_facts() -> (String, Vec<String>) {
    ("arm64".to_string(), Vec::new())
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn cpu_facts() -> (String, Vec<String>) {
    (std::env::consts::ARCH.to_string(), Vec::new())
}

/// Total machine RAM in bytes, from the exec layer where it knows the platform and from
/// the OS itself on Windows (`GlobalMemoryStatusEx`; `ullTotalPhys` is the installed RAM).
fn machine_ram_bytes() -> Option<u64> {
    #[cfg(windows)]
    if let Some(bytes) = windows_ram_bytes() {
        return Some(bytes);
    }
    #[cfg(target_os = "linux")]
    if let Some(bytes) = linux_ram_bytes() {
        return Some(bytes);
    }
    #[cfg(target_os = "macos")]
    if let Some(bytes) = macos_ram_bytes() {
        return Some(bytes);
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_ram_bytes() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in meminfo.lines() {
        let Some(rest) = line.strip_prefix("MemTotal:") else {
            continue;
        };
        let kb: u64 = rest.trim().trim_end_matches(" kB").trim().parse().ok()?;
        return Some(kb.saturating_mul(1024));
    }
    None
}

#[cfg(target_os = "macos")]
fn macos_ram_bytes() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    let name = c"hw.memsize";
    // SAFETY: `name` is NUL-terminated and `bytes`/`len` match `u64`.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut bytes as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of::<u64>()).then_some(bytes)
}

#[cfg(windows)]
fn windows_ram_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a zeroed MEMORYSTATUSEX with its length field set.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0).then_some(status.ullTotalPhys)
}
