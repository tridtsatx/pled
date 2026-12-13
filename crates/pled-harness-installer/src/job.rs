//! The work behind the buttons, run on the installer's Tokio runtime: read the listing, then
//! download, check and place `pled.exe` (all `pled-harness-update`), then hand the Windows
//! side to `pled.exe windows-integration` (`crate::system`, on a blocking thread), as
//! `install.ps1` does.

use std::path::{Path, PathBuf};

use pled_harness_update::ownership::Ownership;
use pled_harness_update::{Progress, Release, fetch_listing, install_with_progress, newest};

use crate::InstallerError;
use crate::plan::{self, EXE, Plan};
use crate::system;

/// How far an install is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Download, verify and place of `pled.exe`.
    Fetch(Progress),
    /// PATH, shortcut, link handler and the "Installed apps" entry.
    Integrate,
}

/// The build with AVX2, and the baseline one every x86_64 CPU runs.
const AVX2_VARIANT: &str = "windows-v3";
const BASELINE_VARIANT: &str = "windows-v2";

/// Where to install or what to uninstall, for this user and environment.
pub fn target_dir() -> Option<PathBuf> {
    let env = std::env::var_os("PLED_INSTALL_DIR").map(PathBuf::from);
    plan::target_dir(
        env.as_deref(),
        system::installed_dir(),
        dirs::data_local_dir().as_deref(),
    )
}

/// Installs the newest build with every extra, no window ([`plan::SILENT_ARG`]); returns the
/// installed `pled.exe`.
pub async fn install_silently() -> Result<PathBuf, InstallerError> {
    let base = plan::base_from(std::env::var("PLED_INSTALL_BASE").ok().as_deref())?;
    let client = pled_harness_update::http_client(None).map_err(InstallerError::Client)?;
    let dir = target_dir().ok_or(InstallerError::NoHome)?;
    let release = offer(&client, &base, pled_harness_update::windows_variant()).await?;
    let plan = Plan {
        base,
        dir,
        shortcut: true,
        path: true,
        links: true,
    };
    install(&client, plan, release, |_| {}).await
}

/// Uninstalls without a window, keeping the user's data.
pub async fn uninstall_silently() -> Result<(), InstallerError> {
    let dir = target_dir().ok_or(InstallerError::NoHome)?;
    uninstall(dir, false).await
}

/// The newest build for `variant` the server at `base` publishes.
pub async fn offer(
    client: &reqwest::Client,
    base: &str,
    variant: &str,
) -> Result<Release, InstallerError> {
    let releases = fetch_listing(client, base).await?;
    pick(&releases, variant, base)
}

/// The newest of `releases` for `variant`. While no AVX2 build is published an AVX2 CPU gets
/// the baseline one, as from `install.ps1`; `pled update` moves it to the AVX2 build once one
/// appears (it checks the CPU itself).
pub fn pick(releases: &[Release], variant: &str, base: &str) -> Result<Release, InstallerError> {
    newest(releases, variant)
        .or_else(|| {
            (variant == AVX2_VARIANT)
                .then(|| newest(releases, BASELINE_VARIANT))
                .flatten()
        })
        .cloned()
        .ok_or_else(|| InstallerError::NoBuild {
            variant: variant.to_string(),
            base: base.to_string(),
        })
}

/// Installs `release` as `plan` says; returns the installed `pled.exe`. A running `pled.exe`
/// there is renamed aside (`pled.exe.old`), like a self-update does.
pub async fn install(
    client: &reqwest::Client,
    plan: Plan,
    release: Release,
    mut report: impl FnMut(Step) + Send,
) -> Result<PathBuf, InstallerError> {
    tokio::fs::create_dir_all(&plan.dir)
        .await
        .map_err(|err| InstallerError::write(&plan.dir, err))?;
    let exe = plan.exe();
    check_exe(&exe)?;
    let args = plan.integration_args();
    install_with_progress(
        client,
        &plan.base,
        &release,
        &exe,
        |step| report(Step::Fetch(step)),
        |download| {
            system::run_pled(download, &args, Some(&plan.dir))?;
            // Another installer may have placed its own pled.exe during the download.
            check_exe(&exe).map(drop)
        },
    )
    .await?;
    report(Step::Integrate);
    let registered = exe.clone();
    blocking(move || system::run_pled(&registered, &args, None).map(drop)).await?;
    Ok(exe)
}

fn check_exe(exe: &Path) -> Result<Ownership, InstallerError> {
    match Ownership::windows_exe(exe) {
        Ok(Ownership::Foreign) => Err(InstallerError::ForeignExe(exe.to_owned())),
        Ok(owner) => Ok(owner),
        Err(source) => Err(InstallerError::Inspect {
            path: exe.to_owned(),
            source,
        }),
    }
}

/// Older builds also remove foreign registrations without --purge. As in install.ps1,
/// require the capability introduced together with selective removal.
fn safe_uninstall_args(help: &[u8], purge: bool) -> Result<Vec<&'static str>, InstallerError> {
    if !help
        .split(u8::is_ascii_whitespace)
        .any(|word| word == b"--check-only")
    {
        return Err(InstallerError::UnsafeUninstall);
    }
    Ok(plan::uninstall_args(purge))
}

/// Only windows-integration knows which files in the shared profiles belong to Harness.
pub async fn uninstall(dir: PathBuf, purge: bool) -> Result<(), InstallerError> {
    blocking(move || {
        let exe = dir.join(EXE);
        if check_exe(&exe)? == Ownership::Missing {
            return Err(InstallerError::NotInstalled(dir));
        }
        let help = system::run_pled(&exe, &["windows-integration", "install", "--help"], None)?;
        let args = safe_uninstall_args(&help, purge)?;
        system::run_pled(&exe, &args, None).map(drop)
    })
    .await
}

async fn blocking(
    work: impl FnOnce() -> Result<(), InstallerError> + Send + 'static,
) -> Result<(), InstallerError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| InstallerError::Task(err.to_string()))?
}

/// The share of a download in thousandths, `None` when the size is unknown. The window only
/// redraws when this moves, not per received chunk.
pub fn permille(done: u64, total: Option<u64>) -> Option<u32> {
    let total = total.filter(|total| *total > 0)?;
    Some(u32::try_from(done.min(total).saturating_mul(1000) / total).unwrap_or(1000))
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod job_tests;
