//! On-demand download of a local model: resumable, size-bounded, verified, installed
//! atomically. Files land in a staging directory (`.partial-<model>`); only when every
//! file has the pinned size and SHA-256 does the directory get renamed into place, so a
//! failed, interrupted or tampered download never leaves something loadable behind.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::LocalError;
use super::catalog::{FileSpec, ModelSpec};

/// A transfer that delivers nothing for this long is abandoned (the part stays for resume).
const STALL_TIMEOUT: Duration = Duration::from_secs(60);

/// Where a download is, for the caller's progress display.
#[derive(Clone, Copy, Debug)]
pub struct Progress<'a> {
    pub file: &'a str,
    /// Bytes of the whole model that are on disk (resumed bytes included).
    pub done: u64,
    pub total: u64,
}

/// Plain `https`, or `http` to this machine (tests, a local mirror).
fn check_url(url: &str) -> Result<(), LocalError> {
    let parsed =
        url::Url::parse(url).map_err(|e| LocalError::Http(format!("bad URL {url}: {e}")))?;
    let loopback = match parsed.host() {
        Some(url::Host::Domain(d)) => d == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    match parsed.scheme() {
        "https" => Ok(()),
        "http" if loopback => Ok(()),
        other => Err(LocalError::Http(format!(
            "refusing {other}:// download (https only, or http to localhost)"
        ))),
    }
}

/// SHA-256 of a file, streamed.
async fn sha256_of(path: &Path) -> Result<String, LocalError> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Check `path` against `file`; on a mismatch delete it (nothing bad is kept).
async fn verify(path: &Path, file: &FileSpec) -> Result<(), LocalError> {
    let len = tokio::fs::metadata(path).await?.len();
    if len != file.size {
        let _ = tokio::fs::remove_file(path).await;
        return Err(LocalError::SizeMismatch {
            file: file.name.clone(),
            expected: file.size,
            got: len,
        });
    }
    let got = sha256_of(path).await?;
    if !got.eq_ignore_ascii_case(&file.sha256) {
        let _ = tokio::fs::remove_file(path).await;
        return Err(LocalError::ChecksumMismatch {
            file: file.name.clone(),
            expected: file.sha256.clone(),
            got,
        });
    }
    Ok(())
}

/// Bring `staging/<file>` into existence, verified; resumes `<file>.part` when it can.
async fn fetch_file(
    client: &pled_harness_net::HttpClient,
    spec: &ModelSpec,
    file: &FileSpec,
    staging: &Path,
    base_done: u64,
    progress: &mut (dyn FnMut(&Progress<'_>) + Send),
) -> Result<(), LocalError> {
    let done_path = staging.join(&file.name);
    let part = staging.join(format!("{}.part", file.name));
    if done_path.is_file() && verify(&done_path, file).await.is_ok() {
        return Ok(());
    }
    let url = format!("{}/{}", spec.base_url.trim_end_matches('/'), file.name);
    let total = spec.total_bytes();

    for attempt in 0..2 {
        let mut have = tokio::fs::metadata(&part).await.map_or(0, |m| m.len());
        if have > file.size {
            let _ = tokio::fs::remove_file(&part).await;
            have = 0;
        }
        if have < file.size {
            let mut request = client.get(&url);
            if have > 0 {
                request = request.header("Range", format!("bytes={have}-"));
            }
            let stalled = |_| LocalError::Http(format!("{url}: no data for {STALL_TIMEOUT:?}"));
            let mut response = tokio::time::timeout(STALL_TIMEOUT, request.send())
                .await
                .map_err(stalled)?
                .map_err(|e| LocalError::Http(format!("{url}: {e}")))?;
            let status = response.status();
            if status.as_u16() == 416 && attempt == 0 {
                // The server disagrees with our partial file: start over.
                let _ = tokio::fs::remove_file(&part).await;
                continue;
            }
            if !status.is_success() {
                return Err(LocalError::Http(format!("{url}: HTTP {status}")));
            }
            // 206 continues the part; a plain 200 (Range ignored) restarts it.
            let resumed = status.as_u16() == 206
                && response
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
            let mut out = if resumed {
                let mut f = tokio::fs::OpenOptions::new()
                    .write(true)
                    .open(&part)
                    .await?;
                f.seek(std::io::SeekFrom::End(0)).await?;
                f
            } else {
                have = 0;
                tokio::fs::File::create(&part).await?
            };
            let mut written = have;
            loop {
                let chunk = tokio::time::timeout(STALL_TIMEOUT, response.chunk())
                    .await
                    .map_err(stalled)?
                    .map_err(|e| LocalError::Http(format!("{url}: {e}")))?;
                let Some(chunk) = chunk else { break };
                written += chunk.len() as u64;
                if written > file.size {
                    drop(out);
                    let _ = tokio::fs::remove_file(&part).await;
                    return Err(LocalError::SizeMismatch {
                        file: file.name.clone(),
                        expected: file.size,
                        got: written,
                    });
                }
                out.write_all(&chunk).await?;
                progress(&Progress {
                    file: &file.name,
                    done: base_done + written,
                    total,
                });
            }
            out.flush().await?;
        }
        verify(&part, file).await?;
        tokio::fs::rename(&part, &done_path).await?;
        return Ok(());
    }
    Err(LocalError::Http(format!(
        "{url}: the server keeps refusing the range"
    )))
}

/// The HTTP client a model download uses: `[provider] proxy` (or the environment), 30 s to
/// connect; a stalled transfer is cut by [`STALL_TIMEOUT`], not by a total deadline.
pub fn http_client(proxy: Option<&str>) -> Result<pled_harness_net::HttpClient, LocalError> {
    let setting = pled_harness_net::ProxySetting::resolve(None, proxy)
        .map_err(|e| LocalError::Http(format!("invalid proxy setting: {e}")))?;
    pled_harness_net::HttpClient::build(&setting, |b| {
        b.connect_timeout(Duration::from_secs(30))
            .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
    })
    .map_err(|e| LocalError::Http(e.to_string()))
}

/// Download `spec` into `models_dir` and return the installed directory. Already installed:
/// returns at once. Safe to rerun after an interruption (resumes), and a checksum or size
/// mismatch aborts without installing anything.
pub async fn download(
    spec: &ModelSpec,
    models_dir: &Path,
    client: &pled_harness_net::HttpClient,
    progress: &mut (dyn FnMut(&Progress<'_>) + Send),
) -> Result<PathBuf, LocalError> {
    let target = spec.dir(models_dir);
    if spec.is_installed(models_dir) {
        return Ok(target);
    }
    check_url(&spec.base_url)?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staging = target.with_file_name(format!(".partial-{name}"));
    tokio::fs::create_dir_all(&staging).await?;

    let mut base_done = 0;
    for file in &spec.files {
        fetch_file(client, spec, file, &staging, base_done, progress).await?;
        base_done += file.size;
    }

    // Everything verified: replace whatever half-installed directory is there, then swap in.
    if tokio::fs::try_exists(&target).await? {
        tokio::fs::remove_dir_all(&target).await?;
    }
    tokio::fs::rename(&staging, &target).await?;
    Ok(target)
}
