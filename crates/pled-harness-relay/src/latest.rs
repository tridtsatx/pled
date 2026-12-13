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

/// What follows the version in a file name of `kind`: `windows-setup`, `macos`, `linux-<variant>`
/// (`linux-v3`, `linux-musl`) or `windows-<variant>` (`windows-v3`), `None` for anything else.
fn tail(kind: &str) -> Option<String> {
    if !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    match kind {
        "windows-setup" => Some("-x86_64-windows-setup.exe".into()),
        "macos" => Some("-aarch64-macos.dmg".into()),
        _ => match kind.split_once('-')? {
            ("linux", v) if !v.is_empty() => Some(format!("-x86_64-linux-{v}")),
            ("windows", v) if !v.is_empty() => Some(format!("-x86_64-windows-{v}.exe")),
            _ => None,
        },
    }
}

/// The file with the highest version among those named `pled-harness-<version><tail>`.
fn newest<'a>(files: &'a [Entry], tail: &str) -> Option<&'a str> {
    files
        .iter()
        .filter_map(|f| {
            let version = f.name.strip_prefix(PREFIX)?.strip_suffix(tail)?;
            let plain = version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            let key = parse_version(version).filter(|_| plain)?;
            Some((key, f.name.as_str()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, name)| name)
}

pub async fn latest(State(app): State<App>, UrlPath(kind): UrlPath<String>) -> Response {
    let (Some(dl), Some(tail)) = (&app.downloads, tail(&kind)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let files = match dl.listing(Product::Harness).await {
        Ok(files) => files,
        Err(e) => {
            log::warn!("latest {kind}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(location) = newest(&files, &tail)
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
