//! `GET|HEAD /download/latest/{kind}`: a stable link to the newest published file of one kind,
//! so the site never hardcodes a version. Answers 302 to `/download/{name}`, 404 when no file of
//! that kind is published. Versions compare numerically (`1.10.0` is newer than `1.9.0`);
//! pre-release names (`1.2.0-rc1`) are never picked.

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pled_harness_types::{is_plain_version, parse_nightly_version, parse_version};

use crate::download::Entry;
use crate::product::Product;
use crate::server::App;

const HARNESS_PREFIX: &str = "pled-harness-";
const ANDROID_RC_PREFIX: &str = "pled-rc-";

/// Candidate `(prefix, suffixes)` for `kind`, ordered by preference on equal version (bundle archives first).
fn spec(kind: &str) -> Option<(&'static str, Vec<String>)> {
    if !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    match kind {
        "windows-setup" => Some((HARNESS_PREFIX, vec!["-x86_64-windows-setup.exe".into()])),
        "macos" => Some((HARNESS_PREFIX, vec!["-aarch64-macos.dmg".into()])),
        "android-rc" => Some((ANDROID_RC_PREFIX, vec!["-arm64.apk".into()])),
        "android" => Some((
            HARNESS_PREFIX,
            vec!["-aarch64-android.tar.gz".into(), "-aarch64-android".into()],
        )),
        _ => match kind.split_once('-')? {
            ("linux", v) if !v.is_empty() => Some((
                HARNESS_PREFIX,
                vec![
                    format!("-x86_64-linux-{v}.tar.gz"),
                    format!("-x86_64-linux-{v}"),
                ],
            )),
            ("windows", v) if !v.is_empty() => Some((
                HARNESS_PREFIX,
                vec![
                    format!("-x86_64-windows-{v}.zip"),
                    format!("-x86_64-windows-{v}.exe"),
                ],
            )),
            _ => None,
        },
    }
}

/// The file with the highest version among `<prefix><version><tail>`; ties prefer earlier tails.
fn newest<'a>(
    files: &'a [Entry],
    prefix: &str,
    tails: &[String],
    nightly: bool,
) -> Option<&'a str> {
    files
        .iter()
        .filter_map(|f| {
            let body = f.name.strip_prefix(prefix)?;
            let (pref_idx, tail) = tails
                .iter()
                .enumerate()
                .find(|(_, tail)| body.ends_with(tail.as_str()))?;
            let version = body.strip_suffix(tail.as_str())?;
            let key = if nightly {
                parse_nightly_version(version)?
            } else {
                (
                    parse_version(version).filter(|_| is_plain_version(version))?,
                    Vec::new(),
                )
            };
            // Higher priority for earlier tails (bundle archives over legacy single binaries).
            Some((key, usize::MAX - pref_idx, f.name.as_str()))
        })
        .max_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)))
        .map(|(_, _, name)| name)
}

pub async fn latest(State(app): State<App>, UrlPath(kind): UrlPath<String>) -> Response {
    let (Some(dl), Some((prefix, tails))) = (&app.downloads, spec(&kind)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let files = match dl.listing(Product::Harness).await {
        Ok(files) => files,
        Err(e) => {
            log::warn!("latest {kind}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(location) = newest(&files, prefix, &tails, false)
        .and_then(|name| HeaderValue::from_str(&format!("/download/{name}")).ok())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        StatusCode::FOUND,
        [
            (header::LOCATION, location),
            // Short: a new release should show up within a minute.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=60"),
            ),
        ],
    )
        .into_response()
}

pub async fn latest_nightly(State(app): State<App>, UrlPath(kind): UrlPath<String>) -> Response {
    let (Some(dl), Some((prefix, tails))) = (&app.downloads, spec(&kind)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let files = match dl.listing_nightly().await {
        Ok(files) => files,
        Err(e) => {
            log::warn!("latest nightly {kind}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(location) = newest(&files, prefix, &tails, true)
        .and_then(|name| HeaderValue::from_str(&format!("/download/nightly/{name}")).ok())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        StatusCode::FOUND,
        [
            (header::LOCATION, location),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=60"),
            ),
        ],
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.to_string(),
            size: 1,
            sha256: None,
        }
    }

    #[test]
    fn picks_newest_stable_and_android_rc() {
        let files = vec![
            entry("pled-harness-1.3.0-x86_64-linux-v4.tar.gz"),
            entry("pled-harness-1.3.1-nightly.20261229-x86_64-linux-v4.tar.gz"),
            entry("pled-rc-1.3.0-arm64.apk"),
            entry("pled-rc-1.3.1-arm64.apk"),
        ];
        let (prefix, tails) = spec("linux-v4").unwrap();
        assert_eq!(
            newest(&files, prefix, &tails, false),
            Some("pled-harness-1.3.0-x86_64-linux-v4.tar.gz")
        );
        let (rc_prefix, rc_tails) = spec("android-rc").unwrap();
        assert_eq!(
            newest(&files, rc_prefix, &rc_tails, false),
            Some("pled-rc-1.3.1-arm64.apk")
        );
    }

    #[test]
    fn picks_newest_nightly_by_date_and_sequence() {
        let files = vec![
            entry("pled-harness-1.3.1-nightly.20261228-x86_64-linux-v3.tar.gz"),
            entry("pled-harness-1.3.1-nightly.20261229-x86_64-linux-v3.tar.gz"),
            entry("pled-harness-1.3.1-nightly.20261229.2-x86_64-linux-v3.tar.gz"),
            entry("pled-harness-1.3.1-x86_64-linux-v3.tar.gz"),
        ];
        let (prefix, tails) = spec("linux-v3").unwrap();
        assert_eq!(
            newest(&files, prefix, &tails, true),
            Some("pled-harness-1.3.1-nightly.20261229.2-x86_64-linux-v3.tar.gz")
        );
    }
}
