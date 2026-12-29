//! `/downloads.json`: which release files the server has.

use std::time::Duration;

use pled_harness_types::parse_version;
use serde::Deserialize;

use crate::{UpdateError, join};

/// The listing is a few KiB; anything bigger is not the listing.
const LISTING_MAX_BYTES: usize = 1 << 20;
/// Total deadline for reading a small metadata response (`/downloads.json` or `.sha256`).
const METADATA_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Releases kept from one listing (the newest of a variant is all that is used).
const RELEASES_MAX: usize = 512;
/// A Windows release is a bare executable.
const WINDOWS_SUFFIX: &str = ".exe";
/// The Windows installer, `pled-harness-1.2.0-x86_64-windows-setup.exe`: published next to the
/// builds, but it installs them, it is not one, so no update ever replaces `pled.exe` with it.
pub const WINDOWS_SETUP_SUFFIX: &str = "-x86_64-windows-setup.exe";
/// The macOS release is one disk image, `pled-harness-1.2.0-aarch64-macos.dmg`; its variant is `macos`.
const MACOS_SUFFIX: &str = "-aarch64-macos.dmg";
/// The variant of the macOS disk image.
pub const MACOS_VARIANT: &str = "macos";

/// One published binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// The file name: `pled-harness-1.1.0-x86_64-linux-v4`.
    pub name: String,
    /// `1.1.0`.
    pub version: String,
    /// `v3`, `v4`, `musl` or `macos`.
    pub variant: String,
    pub size: Option<u64>,
    /// Lowercase hex, when the listing carries it.
    pub sha256: Option<String>,
}

#[derive(Deserialize)]
struct Listing {
    #[serde(default)]
    files: Vec<ListedFile>,
}

#[derive(Deserialize)]
struct ListedFile {
    name: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
}

/// Reads a listing. Files that are not a release binary (`.sha256` files, source
/// tarballs, pre-release builds, other platforms) are left out.
pub fn parse(json: &str) -> Result<Vec<Release>, UpdateError> {
    let listing: Listing =
        serde_json::from_str(json).map_err(|err| UpdateError::Listing(err.to_string()))?;
    Ok(listing
        .files
        .into_iter()
        .filter_map(|file| {
            let (version, variant) = parse_name(&file.name)?;
            Some(Release {
                version,
                variant,
                size: file.size,
                sha256: file
                    .sha256
                    .filter(|hex| is_sha256(hex))
                    .map(|hex| hex.to_lowercase()),
                name: file.name,
            })
        })
        .take(RELEASES_MAX)
        .collect())
}

/// `pled-harness-1.1.0-x86_64-linux-v4` (or `.tar.gz`) is `("1.1.0", "v4")`,
/// `pled-harness-1.2.0-x86_64-windows-v3.exe` (or `.zip`) is `("1.2.0", "windows-v3")`,
/// `pled-harness-1.2.0-aarch64-macos.dmg` is `("1.2.0", "macos")`. The version must be
/// plain dotted numbers: `1.2.0-rc1` is a pre-release and is not offered. The installer
/// (`...-x86_64-windows-setup.exe`) is not a release binary.
pub fn parse_name(name: &str) -> Option<(String, String)> {
    if name.ends_with(WINDOWS_SETUP_SUFFIX) {
        return None;
    }
    let rest = name.strip_prefix("pled-harness-")?;
    let (version, variant) = match rest.strip_suffix(MACOS_SUFFIX) {
        Some(version) => (version, MACOS_VARIANT.to_string()),
        None => {
            let rest = rest
                .strip_suffix(".tar.gz")
                .or_else(|| rest.strip_suffix(".zip"))
                .or_else(|| rest.strip_suffix(WINDOWS_SUFFIX))
                .unwrap_or(rest);
            // A Windows variant is namespaced (`windows-v3`) so it never collides with a
            // Linux one; the file itself is the same shape.
            match rest.split_once("-x86_64-windows-") {
                Some((version, variant)) => (version, format!("windows-{variant}")),
                None => {
                    let (version, variant) = rest.split_once("-x86_64-linux-")?;
                    (version, variant.to_string())
                }
            }
        }
    };
    let plain = version.chars().all(|c| c.is_ascii_digit() || c == '.');
    let named = !variant.is_empty()
        && variant
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    (plain && named && parse_version(version).is_some()).then(|| (version.to_string(), variant))
}

/// The highest version published for `variant`; on equal version, bundle archives win.
pub fn newest<'a>(releases: &'a [Release], variant: &str) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|release| release.variant == variant)
        .max_by_key(|release| {
            let is_bundle = release.name.ends_with(".tar.gz") || release.name.ends_with(".zip");
            (parse_version(&release.version), is_bundle)
        })
}

pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// Downloads and reads `<base>/downloads.json`.
pub async fn fetch_listing(
    client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<Release>, UpdateError> {
    let response = client.get(join(base_url, "downloads.json")).send().await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let body = read_capped(response, LISTING_MAX_BYTES).await?;
    parse(&String::from_utf8_lossy(&body))
}

/// The body of `response`, failing once it passes `cap` bytes or [`METADATA_READ_TIMEOUT`].
pub(crate) async fn read_capped(
    mut response: reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, UpdateError> {
    read_capped_with_timeout(&mut response, cap, METADATA_READ_TIMEOUT).await
}

pub(crate) async fn read_capped_with_timeout(
    response: &mut reqwest::Response,
    cap: usize,
    timeout: Duration,
) -> Result<Vec<u8>, UpdateError> {
    pled_harness_net::read_body_capped_with_timeout(response, cap, timeout)
        .await
        .map_err(|err| match err {
            pled_harness_net::ReadBodyError::TooLarge { limit } => {
                UpdateError::Listing(format!("more than {limit} bytes"))
            }
            pled_harness_net::ReadBodyError::TimedOut { .. } => UpdateError::Timeout,
            pled_harness_net::ReadBodyError::Read(source) => UpdateError::Http(source),
        })
}
