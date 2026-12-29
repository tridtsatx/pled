//! `GET|HEAD /download/latest/{kind}`: a stable link to the newest published file of one kind,
//! so the site never hardcodes a version. Answers 302 to `/download/{name}`, 404 when no file of
//! that kind is published. Versions compare numerically (`1.10.0` is newer than `1.9.0`);
//! pre-release names (`1.2.0-rc1`) are never picked.

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pled_harness_types::parse_version;

use crate::download::Entry;
use crate::product::Product;
use crate::server::App;

const PREFIX: &str = "pled-harness-";

/// Candidate suffixes for `kind`, ordered by preference on equal version (bundle archives first).
fn tails(kind: &str) -> Option<Vec<String>> {
    if !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    match kind {
        "windows-setup" => Some(vec!["-x86_64-windows-setup.exe".into()]),
        "macos" => Some(vec!["-aarch64-macos.dmg".into()]),
        _ => match kind.split_once('-')? {
            ("linux", v) if !v.is_empty() => Some(vec![
                format!("-x86_64-linux-{v}.tar.gz"),
                format!("-x86_64-linux-{v}"),
            ]),
            ("windows", v) if !v.is_empty() => Some(vec![
                format!("-x86_64-windows-{v}.zip"),
                format!("-x86_64-windows-{v}.exe"),
            ]),
            _ => None,
        },
    }
}

/// The file with the highest version among `pled-harness-<version><tail>`; ties prefer earlier tails.
fn newest<'a>(files: &'a [Entry], tails: &[String]) -> Option<&'a str> {
    files
        .iter()
        .filter_map(|f| {
            let body = f.name.strip_prefix(PREFIX)?;
            let (pref_idx, tail) = tails
                .iter()
                .enumerate()
                .find(|(_, tail)| body.ends_with(tail.as_str()))?;
            let version = body.strip_suffix(tail.as_str())?;
            let plain = version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            let key = parse_version(version).filter(|_| plain)?;
            // Higher priority for earlier tails (bundle archives over legacy single binaries).
            Some((key, usize::MAX - pref_idx, f.name.as_str()))
        })
        .max_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)))
        .map(|(_, _, name)| name)
}

pub async fn latest(State(app): State<App>, UrlPath(kind): UrlPath<String>) -> Response {
    let (Some(dl), Some(tails)) = (&app.downloads, tails(&kind)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let files = match dl.listing(Product::Harness).await {
        Ok(files) => files,
        Err(e) => {
            log::warn!("latest {kind}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(location) = newest(&files, &tails)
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
