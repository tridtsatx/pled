//! Downloading a release and putting it in place of the running binary.
//!
//! Every step before the final swap works on a temp file next to the binary (same
//! filesystem, so a rename is atomic): download, size and sha256 check, `chmod 755`,
//! `--version` run. Anything that fails leaves the installed binary untouched and the
//! temp file removed. A running daemon keeps its old inode, so nothing running breaks.
//!
//! On Unix the swap is one rename over the running file. Windows cannot overwrite or
//! delete a running `.exe`, but it can rename it: the running binary becomes
//! `pled.exe.old` (removed at the next start, see [`remove_old`]) and the new one
//! takes its name.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::process::Command;

use crate::UpdateError;
use crate::listing::{Release, artifact_url, is_sha256, read_capped};
use pled_harness_types::UpdateChannel;

/// A release binary is tens of MiB; this is a ceiling against a hostile or broken server.
const DOWNLOAD_MAX_BYTES: u64 = 1 << 30;
/// The whole download, from the request to the last byte.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Per-chunk stall cap so a silent server fails even on a client without a read timeout.
const CHUNK_STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// `--version` of the new binary must answer within this.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
/// `<hex>  <name>` plus slack.
const SHA_FILE_MAX_BYTES: usize = 4096;
/// A fresh executable can be briefly "busy" when another thread forked while its
/// write handle was still open; a retry after the handle closed in the child succeeds.
const BUSY_RETRIES: u32 = 5;
const BUSY_PAUSE: Duration = Duration::from_millis(100);

/// How far an install is, for a front end that shows it (the Windows installer). Reported
/// in order; `Download` once per received chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// `done` bytes of `total` (the listing's size, when it gives one) are in.
    Download { done: u64, total: Option<u64> },
    /// The download is complete; its sha256 and `--version` are being checked.
    Verify,
    /// Verified; moving it into place.
    Place,
}

/// What an install left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// The file that was replaced.
    pub path: PathBuf,
}

/// Replaces `exe` (a resolved path, see [`crate::replaceable_exe`]) with `release`.
pub async fn install(
    client: &reqwest::Client,
    base_url: &str,
    release: &Release,
    exe: &Path,
) -> Result<Installed, UpdateError> {
    install_for_channel(client, base_url, UpdateChannel::Stable, release, exe).await
}

/// Replaces `exe` with `release` downloaded from `channel`.
pub async fn install_for_channel(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
    exe: &Path,
) -> Result<Installed, UpdateError> {
    install_with_progress_for_channel(client, base_url, channel, release, exe, |_| {}, |_| Ok(()))
        .await
}

/// [`install`], telling `progress` how far it is. `exe` may not exist yet (a first
/// install); its directory must. `before_place` sees the verified temporary
/// executable. An error aborts before any rename, including the Windows .old swap.
pub async fn install_with_progress<E: From<UpdateError>>(
    client: &reqwest::Client,
    base_url: &str,
    release: &Release,
    exe: &Path,
    progress: impl FnMut(Progress) + Send,
    before_place: impl FnOnce(&Path) -> Result<(), E> + Send,
) -> Result<Installed, E> {
    install_with_progress_for_channel(
        client,
        base_url,
        UpdateChannel::Stable,
        release,
        exe,
        progress,
        before_place,
    )
    .await
}

/// [`install_with_progress`] for an explicit [`UpdateChannel`].
pub async fn install_with_progress_for_channel<E: From<UpdateError>>(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
    exe: &Path,
    mut progress: impl FnMut(Progress) + Send,
    before_place: impl FnOnce(&Path) -> Result<(), E> + Send,
) -> Result<Installed, E> {
    let dir = exe.parent().ok_or_else(|| {
        UpdateError::io("locating the binary", std::io::ErrorKind::NotFound.into())
    })?;
    let (primary, companions) = tokio::time::timeout(
        DOWNLOAD_TIMEOUT,
        download_verified_bundle(client, base_url, channel, release, exe, &mut progress),
    )
    .await
    .map_err(|_| UpdateError::Timeout)??;
    progress(Progress::Place);
    before_place(&primary)?;
    // For bundle archives, place every binary at its own canonical name inside `dir`
    // so an update triggered from inside `pled-daemon` never overwrites `pled-daemon`
    // with `pled` and leaves `pled` untouched.
    let primary_target = if is_archive_bundle(&release.name) {
        dir.join(format!("pled{}", std::env::consts::EXE_SUFFIX))
    } else {
        exe.to_path_buf()
    };
    let mut replacements: Vec<(tempfile::TempPath, PathBuf)> = companions
        .into_iter()
        .map(|(name, p)| (p, dir.join(name)))
        .collect();
    replacements.push((primary, primary_target.clone()));
    swap_all(replacements)?;
    Ok(Installed {
        version: release.version.clone(),
        path: primary_target,
    })
}

/// Replaces every `(new_temp, target)` pair and rolls back already-placed targets if a later
/// rename fails, preventing mixed-version `pled`/`pled-daemon`/`pled-doc-worker` installs.
pub(crate) fn swap_all(
    replacements: Vec<(tempfile::TempPath, PathBuf)>,
) -> Result<(), UpdateError> {
    if replacements.len() == 1 {
        let mut iter = replacements.into_iter();
        let (path, target) = iter.next().expect("len == 1");
        return swap(path, &target);
    }
    let mut backups: Vec<(PathBuf, Option<PathBuf>)> = Vec::with_capacity(replacements.len());
    for (new_path, target) in replacements {
        let backup = if target.exists() {
            let bak = next_backup_path(&target);
            if let Err(err) = std::fs::rename(&target, &bak) {
                rollback_backups(&backups);
                return Err(UpdateError::io(
                    format!("backing up {}", target.display()),
                    err,
                ));
            }
            Some(bak)
        } else {
            None
        };
        if let Err(err) = new_path.persist(&target) {
            if let Some(bak) = &backup {
                let _ = std::fs::rename(bak, &target);
            }
            rollback_backups(&backups);
            return Err(UpdateError::io(
                format!("replacing {}", target.display()),
                err.error,
            ));
        }
        backups.push((target, backup));
    }
    for (_, backup) in backups {
        if let Some(bak) = backup {
            let _ = std::fs::remove_file(bak);
        }
    }
    Ok(())
}

fn next_backup_path(target: &Path) -> PathBuf {
    for n in 0..=MAX_OLD {
        let cand = old_path_n(target, n);
        if !cand.exists() {
            return cand;
        }
    }
    old_path_n(target, MAX_OLD)
}

fn rollback_backups(backups: &[(PathBuf, Option<PathBuf>)]) {
    for (target, backup) in backups.iter().rev() {
        match backup {
            Some(bak) => {
                let _ = std::fs::remove_file(target);
                let _ = std::fs::rename(bak, target);
            }
            None => {
                let _ = std::fs::remove_file(target);
            }
        }
    }
}

fn is_archive_bundle(name: &str) -> bool {
    name.ends_with(".tar.gz") || name.ends_with(".zip")
}

async fn download_verified_bundle(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
    exe: &Path,
    progress: &mut (impl FnMut(Progress) + Send),
) -> Result<(tempfile::TempPath, Vec<(String, tempfile::TempPath)>), UpdateError> {
    if !is_archive_bundle(&release.name) {
        let single = download_verified(client, base_url, channel, release, exe, progress).await?;
        return Ok((single, Vec::new()));
    }
    let dir = exe.parent().ok_or_else(|| {
        UpdateError::io("locating the binary", std::io::ErrorKind::NotFound.into())
    })?;
    let expected = expected_sha(client, base_url, channel, release).await?;
    let suffix = if release.name.ends_with(".tar.gz") {
        ".tar.gz"
    } else {
        ".zip"
    };
    let mut temp = tempfile::Builder::new()
        .prefix(".pled-bundle-")
        .suffix(suffix)
        .tempfile_in(dir)
        .map_err(|err| UpdateError::io(format!("creating a file in {}", dir.display()), err))?;
    let digest = download(
        client,
        base_url,
        channel,
        release,
        temp.as_file_mut(),
        progress,
    )
    .await?;
    progress(Progress::Verify);
    if digest != expected {
        return Err(UpdateError::Mismatch(format!(
            "sha256 is {digest}, expected {expected}"
        )));
    }
    let archive_path = temp.into_temp_path();
    let dir_buf = dir.to_path_buf();
    let is_targz = suffix == ".tar.gz";
    let version = release.version.clone();
    let extracted = tokio::task::spawn_blocking(move || {
        extract_bundle(&archive_path, &dir_buf, is_targz, &version)
    })
    .await
    .map_err(|err| UpdateError::BadBinary {
        version: release.version.clone(),
        detail: format!("bundle extract task failed: {err}"),
    })??;
    let mut primary = None;
    let mut companions = Vec::new();
    let primary_name = format!("pled{}", std::env::consts::EXE_SUFFIX);
    for (name, path) in extracted {
        if name == primary_name {
            primary = Some(path);
        } else {
            companions.push((name, path));
        }
    }
    let Some(primary) = primary else {
        return Err(UpdateError::BadBinary {
            version: release.version.clone(),
            detail: format!("bundle is missing {primary_name}"),
        });
    };
    check_version(&primary, &release.version).await?;
    for (_, companion_path) in &companions {
        check_version(companion_path, &release.version).await?;
    }
    Ok((primary, companions))
}

fn allowed_bundle_name(raw: &str, version: &str) -> Result<String, UpdateError> {
    let trimmed = raw.strip_prefix("./").unwrap_or(raw);
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(UpdateError::BadBinary {
            version: version.to_string(),
            detail: format!("disallowed bundle entry path {raw:?}"),
        });
    }
    let suffix = std::env::consts::EXE_SUFFIX;
    let allowed = [
        format!("pled{suffix}"),
        format!("pled-daemon{suffix}"),
        format!("pled-doc-worker{suffix}"),
    ];
    if allowed.iter().any(|name| name == trimmed) {
        Ok(trimmed.to_string())
    } else {
        Err(UpdateError::BadBinary {
            version: version.to_string(),
            detail: format!("unexpected bundle entry {raw:?}"),
        })
    }
}

fn extract_bundle(
    archive_path: &Path,
    dir: &Path,
    is_targz: bool,
    version: &str,
) -> Result<Vec<(String, tempfile::TempPath)>, UpdateError> {
    let file = std::fs::File::open(archive_path)
        .map_err(|err| UpdateError::io("opening bundle archive", err))?;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if is_targz {
        let dec = flate2::read::GzDecoder::new(file);
        let mut archive = tar::Archive::new(dec);
        let entries = archive.entries().map_err(|err| UpdateError::BadBinary {
            version: version.to_string(),
            detail: format!("invalid tar.gz archive: {err}"),
        })?;
        for entry in entries {
            let mut entry = entry.map_err(|err| UpdateError::BadBinary {
                version: version.to_string(),
                detail: format!("corrupt tar entry: {err}"),
            })?;
            let entry_type = entry.header().entry_type();
            if entry_type.is_dir() {
                continue;
            }
            if !entry_type.is_file() {
                return Err(UpdateError::BadBinary {
                    version: version.to_string(),
                    detail: "bundle contains a non-regular file entry".to_string(),
                });
            }
            let raw_path = entry.path().map_err(|err| UpdateError::BadBinary {
                version: version.to_string(),
                detail: format!("invalid tar entry path: {err}"),
            })?;
            let raw = raw_path.to_string_lossy();
            let name = allowed_bundle_name(&raw, version)?;
            if !seen.insert(name.clone()) {
                return Err(UpdateError::BadBinary {
                    version: version.to_string(),
                    detail: format!("duplicate bundle entry {name}"),
                });
            }
            let mut dest = tempfile::Builder::new()
                .prefix(".pled-update-")
                .suffix(std::env::consts::EXE_SUFFIX)
                .tempfile_in(dir)
                .map_err(|err| {
                    UpdateError::io(format!("creating a file in {}", dir.display()), err)
                })?;
            std::io::copy(&mut entry, dest.as_file_mut())
                .map_err(|err| UpdateError::io(format!("extracting {name}"), err))?;
            set_executable(dest.as_file())?;
            dest.as_file_mut()
                .flush()
                .map_err(|err| UpdateError::io(format!("flushing {name}"), err))?;
            out.push((name, dest.into_temp_path()));
        }
    } else {
        let mut archive = zip::ZipArchive::new(file).map_err(|err| UpdateError::BadBinary {
            version: version.to_string(),
            detail: format!("invalid zip archive: {err}"),
        })?;
        for idx in 0..archive.len() {
            let mut entry = archive
                .by_index(idx)
                .map_err(|err| UpdateError::BadBinary {
                    version: version.to_string(),
                    detail: format!("corrupt zip entry: {err}"),
                })?;
            if entry.is_dir() {
                continue;
            }
            if entry.is_symlink() {
                return Err(UpdateError::BadBinary {
                    version: version.to_string(),
                    detail: "bundle contains a symlink entry".to_string(),
                });
            }
            let raw = entry.name().map_err(|err| UpdateError::BadBinary {
                version: version.to_string(),
                detail: format!("invalid zip entry name: {err}"),
            })?;
            let name = allowed_bundle_name(&raw, version)?;
            if !seen.insert(name.clone()) {
                return Err(UpdateError::BadBinary {
                    version: version.to_string(),
                    detail: format!("duplicate bundle entry {name}"),
                });
            }
            let mut dest = tempfile::Builder::new()
                .prefix(".pled-update-")
                .suffix(std::env::consts::EXE_SUFFIX)
                .tempfile_in(dir)
                .map_err(|err| {
                    UpdateError::io(format!("creating a file in {}", dir.display()), err)
                })?;
            std::io::copy(&mut entry, dest.as_file_mut())
                .map_err(|err| UpdateError::io(format!("extracting {name}"), err))?;
            set_executable(dest.as_file())?;
            dest.as_file_mut()
                .flush()
                .map_err(|err| UpdateError::io(format!("flushing {name}"), err))?;
            out.push((name, dest.into_temp_path()));
        }
    }
    Ok(out)
}

async fn download_verified(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
    exe: &Path,
    progress: &mut (impl FnMut(Progress) + Send),
) -> Result<tempfile::TempPath, UpdateError> {
    if release.name.ends_with(".dmg") {
        // A disk image is not a binary: the installer owns the app bundle.
        return Err(UpdateError::NotABinary(release.name.clone()));
    }
    let dir = exe.parent().ok_or_else(|| {
        UpdateError::io("locating the binary", std::io::ErrorKind::NotFound.into())
    })?;
    let expected = expected_sha(client, base_url, channel, release).await?;
    // Windows decides by extension whether a file is a program: the temp copy needs `.exe`
    // for the `--version` run below.
    let mut temp = tempfile::Builder::new()
        .prefix(".pled-update-")
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(dir)
        .map_err(|err| UpdateError::io(format!("creating a file in {}", dir.display()), err))?;
    let digest = download(
        client,
        base_url,
        channel,
        release,
        temp.as_file_mut(),
        progress,
    )
    .await?;
    progress(Progress::Verify);
    if digest != expected {
        return Err(UpdateError::Mismatch(format!(
            "sha256 is {digest}, expected {expected}"
        )));
    }
    set_executable(temp.as_file())?;
    // Close the write handle before running the file.
    let path = temp.into_temp_path();
    check_version(&path, &release.version).await?;
    Ok(path)
}

/// Puts `new` (a verified file next to `exe`) in place of `exe`.
#[cfg(not(windows))]
fn swap(new: tempfile::TempPath, exe: &Path) -> Result<(), UpdateError> {
    new.persist(exe)
        .map(|_| ())
        .map_err(|err| UpdateError::io(format!("replacing {}", exe.display()), err.error))
}

#[cfg(windows)]
use swap_windows as swap;

/// Windows cannot overwrite or delete a running `.exe`, but it can rename it: `exe`
/// becomes `<exe>.old` and `new` takes its name. A failed move puts the old one back,
/// so there is never half an install. A first install (no `exe` yet) is the plain move.
#[cfg(any(windows, test))]
pub(super) fn swap_windows(new: tempfile::TempPath, exe: &Path) -> Result<(), UpdateError> {
    if !exe.exists() {
        return new
            .persist(exe)
            .map(|_| ())
            .map_err(|err| UpdateError::io(format!("creating {}", exe.display()), err.error));
    }
    // Leftovers of earlier updates go first; one a still-running daemon holds stays, and
    // the running binary moves aside under the next free name instead.
    remove_old(exe);
    let old = free_old_path(exe);
    std::fs::rename(exe, &old)
        .map_err(|err| UpdateError::io(format!("renaming {}", exe.display()), err))?;
    // Keep the temp guard until placement succeeds; even a failure clearing the
    // temporary attribute on Windows must put the original executable back.
    if let Err(err) = new.persist(exe) {
        std::fs::rename(&old, exe).map_err(|restore| {
            UpdateError::io(
                format!("restoring {} from {}", exe.display(), old.display()),
                restore,
            )
        })?;
        return Err(UpdateError::io(
            format!("moving the update into {}", exe.display()),
            err.error,
        ));
    }
    Ok(())
}

/// How many rename-aside names (`pled.exe.old`, `pled.exe.old.1` …) a run looks at: each
/// one is a daemon from an earlier update still running, so a handful is plenty.
const MAX_OLD: usize = 8;

/// The running binary's rename-aside name: `pled.exe` → `pled.exe.old`; `n > 0` gives
/// `pled.exe.old.<n>`, used while an older `.old` is still held by its daemon.
pub(crate) fn old_path_n(exe: &Path, n: usize) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".old");
    if n > 0 {
        name.push(format!(".{n}"));
    }
    PathBuf::from(name)
}

/// Every rename-aside name an update may have left next to `exe`.
pub fn old_paths(exe: &Path) -> Vec<PathBuf> {
    (0..=MAX_OLD).map(|n| old_path_n(exe, n)).collect()
}

/// The first rename-aside name that is free (absent after [`remove_old`]).
#[cfg(any(windows, test))]
fn free_old_path(exe: &Path) -> PathBuf {
    (0..MAX_OLD)
        .map(|n| old_path_n(exe, n))
        .find(|path| !path.exists())
        .unwrap_or_else(|| old_path_n(exe, MAX_OLD))
}

/// Removes the `pled.exe.old*` files earlier updates left. A daemon that still runs from
/// one holds it until it restarts; then that removal fails and a later start retries.
/// One attempt each, no wait: called at start and before a swap, on Windows only (Unix
/// replaces the file in one rename and leaves nothing behind).
pub fn remove_old(exe: &Path) {
    if !cfg!(windows) {
        return;
    }
    for old in old_paths(exe) {
        match std::fs::remove_file(&old) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                log::debug!("cannot remove {}: {err}", old.display());
            }
            _ => {}
        }
    }
}

/// The digest the download must have: the listing's, or the one in `<name>.sha256`.
async fn expected_sha(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
) -> Result<String, UpdateError> {
    if let Some(hex) = &release.sha256 {
        return Ok(hex.clone());
    }
    let url = artifact_url(base_url, channel, &format!("{}.sha256", release.name));
    let response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let body = read_capped(response, SHA_FILE_MAX_BYTES).await?;
    let text = String::from_utf8_lossy(&body);
    let hex = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if !is_sha256(&hex) {
        return Err(UpdateError::Mismatch(format!(
            "{}.sha256 holds no sha256",
            release.name
        )));
    }
    Ok(hex)
}

/// Streams the release into `file` and returns its sha256 (lowercase hex).
async fn download(
    client: &reqwest::Client,
    base_url: &str,
    channel: UpdateChannel,
    release: &Release,
    file: &mut std::fs::File,
    progress: &mut (impl FnMut(Progress) + Send),
) -> Result<String, UpdateError> {
    let url = artifact_url(base_url, channel, &release.name);
    let mut response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    stream_download(
        &mut response,
        release.size,
        file,
        progress,
        CHUNK_STALL_TIMEOUT,
        DOWNLOAD_TIMEOUT,
    )
    .await
}

/// Streams `response` directly to `file` while hashing SHA-256 and reporting progress,
/// bounding each chunk read by `stall_timeout` and the overall stream by `total_timeout`.
pub(crate) async fn stream_download(
    response: &mut reqwest::Response,
    listed_size: Option<u64>,
    file: &mut std::fs::File,
    progress: &mut (impl FnMut(Progress) + Send),
    stall_timeout: Duration,
    total_timeout: Duration,
) -> Result<String, UpdateError> {
    let cap = listed_size
        .unwrap_or(DOWNLOAD_MAX_BYTES)
        .min(DOWNLOAD_MAX_BYTES);
    if response.content_length().is_some_and(|len| len > cap) {
        return Err(UpdateError::Mismatch(format!("more than {cap} bytes")));
    }
    let deadline = Instant::now().checked_add(total_timeout);
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    loop {
        let wait = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(UpdateError::Timeout);
                }
                remaining.min(stall_timeout)
            }
            None => stall_timeout,
        };
        if wait.is_zero() {
            return Err(UpdateError::Timeout);
        }
        let Some(chunk) = tokio::time::timeout(wait, response.chunk())
            .await
            .map_err(|_| UpdateError::Timeout)??
        else {
            break;
        };
        // `total <= cap` holds, so `cap - total` cannot underflow.
        if chunk.len() as u64 > cap - total {
            return Err(UpdateError::Mismatch(format!("more than {cap} bytes")));
        }
        total += chunk.len() as u64;
        hasher.update(&chunk);
        file.write_all(&chunk)
            .map_err(|err| UpdateError::io("writing the download", err))?;
        progress(Progress::Download {
            done: total,
            total: listed_size,
        });
    }
    if let Some(size) = listed_size
        && total != size
    {
        return Err(UpdateError::Mismatch(format!(
            "{total} bytes, the listing says {size}"
        )));
    }
    file.flush()
        .map_err(|err| UpdateError::io("writing the download", err))?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(unix)]
fn set_executable(file: &std::fs::File) -> Result<(), UpdateError> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
        .map_err(|err| UpdateError::io("making the download executable", err))
}

#[cfg(not(unix))]
fn set_executable(_file: &std::fs::File) -> Result<(), UpdateError> {
    Ok(())
}

/// Runs `<binary> --version` and requires `version` in its words.
async fn check_version(binary: &Path, version: &str) -> Result<(), UpdateError> {
    let bad = |detail: String| UpdateError::BadBinary {
        version: version.to_string(),
        detail,
    };
    let mut attempt = 0;
    let output = loop {
        let mut cmd = Command::new(binary);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        // The updater runs in the daemon and the GUI: no console window for the check.
        pled_harness_sys::hide_console_window_tokio(&mut cmd);
        let run = cmd.output();
        match tokio::time::timeout(VERSION_TIMEOUT, run).await {
            Err(_) => return Err(bad("--version did not answer".to_string())),
            Ok(Err(err)) if is_busy(&err) && attempt < BUSY_RETRIES => {
                attempt += 1;
                tokio::time::sleep(BUSY_PAUSE).await;
            }
            Ok(Err(err)) => return Err(bad(err.to_string())),
            Ok(Ok(output)) => break output,
        }
    };
    if !output.status.success() {
        return Err(bad(format!("--version exited with {}", output.status)));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.split_whitespace().any(|word| word == version) {
        Ok(())
    } else {
        Err(bad(format!("--version says {:?}", stdout.trim())))
    }
}

/// A file another process holds for a moment: on Unix `ETXTBSY`; on Windows
/// `ERROR_ACCESS_DENIED` (5), `ERROR_SHARING_VIOLATION` (32) or `ERROR_LOCK_VIOLATION`
/// (33), which is how a running or antivirus-scanned `.exe` refuses to start.
pub(crate) fn is_busy(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::ExecutableFileBusy {
        return true;
    }
    cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33))
}
