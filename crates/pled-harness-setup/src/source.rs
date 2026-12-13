//! Where a setup file comes from: a local path or an `https://` URL, both read
//! with the [`MAX_BUNDLE_BYTES`] cap.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use url::Url;

use crate::{MAX_BUNDLE_BYTES, SetupError};

#[cfg(test)]
#[path = "source_tests.rs"]
mod source_tests;

const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: usize = 5;

/// The argument of `pled setup <arg>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Path(PathBuf),
    Url(Url),
}

impl Source {
    /// `https://…` is a URL; `http://` and other schemes are refused; anything else
    /// is a path (a Windows drive letter like `C:\x` is not taken for a scheme).
    pub fn detect(arg: &str) -> Result<Self, SetupError> {
        let arg = arg.trim();
        if let Some((scheme, _)) = arg.split_once("://")
            && scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        {
            return match scheme.to_ascii_lowercase().as_str() {
                "https" => {
                    let url = Url::parse(arg)
                        .map_err(|e| SetupError::Download(format!("invalid URL: {e}")))?;
                    if url.host_str().is_none_or(str::is_empty) {
                        return Err(SetupError::Download("the URL has no host".to_owned()));
                    }
                    Ok(Self::Url(url))
                }
                "http" => Err(SetupError::InsecureUrl(arg.to_owned())),
                other => Err(SetupError::UnsupportedScheme(other.to_owned())),
            };
        }
        Ok(Self::Path(PathBuf::from(arg)))
    }
}

/// Read a local setup file, refusing anything over the cap before reading it whole.
pub fn read_path(path: &Path) -> Result<String, SetupError> {
    let read_err = |source| SetupError::Read {
        path: path.to_path_buf(),
        source,
    };
    let file = std::fs::File::open(path).map_err(read_err)?;
    let mut buf = Vec::new();
    file.take(MAX_BUNDLE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(read_err)?;
    if buf.len() > MAX_BUNDLE_BYTES {
        return Err(SetupError::TooLarge {
            max: MAX_BUNDLE_BYTES,
        });
    }
    String::from_utf8(buf).map_err(|_| SetupError::NotUtf8)
}

/// Download a setup file over https only (redirects included), through the
/// configured proxy (`[provider] proxy`), with a timeout and the size cap.
pub async fn fetch(url: &Url, proxy: Option<&str>) -> Result<String, SetupError> {
    if url.scheme() != "https" {
        return Err(SetupError::InsecureUrl(url.to_string()));
    }
    let setting = pled_harness_net::ProxySetting::resolve(None, proxy)
        .map_err(|e| SetupError::Download(e.to_string()))?;
    let client = pled_harness_net::client_builder(&setting)
        .map_err(|e| SetupError::Download(e.to_string()))?
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() != "https" {
                attempt.error("redirect to a non-https URL")
            } else if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| SetupError::Download(e.to_string()))?;
    let response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|e| SetupError::Download(e.without_url().to_string()))?;
    read_body(response).await
}

/// The capped, UTF-8, non-HTML body of a successful response.
async fn read_body(mut response: reqwest::Response) -> Result<String, SetupError> {
    let status = response.status();
    if !status.is_success() {
        return Err(SetupError::Download(format!("server answered {status}")));
    }
    let too_large = SetupError::TooLarge {
        max: MAX_BUNDLE_BYTES,
    };
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BUNDLE_BYTES as u64)
    {
        return Err(too_large);
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| SetupError::Download(e.without_url().to_string()))?
    {
        if buf.len() + chunk.len() > MAX_BUNDLE_BYTES {
            return Err(too_large);
        }
        buf.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(buf).map_err(|_| SetupError::NotUtf8)?;
    if looks_like_html(&text) {
        return Err(SetupError::Html);
    }
    Ok(text)
}

/// A gist or paste page instead of its raw file.
fn looks_like_html(text: &str) -> bool {
    let head: String = text.trim_start().chars().take(64).collect();
    let head = head.to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}
