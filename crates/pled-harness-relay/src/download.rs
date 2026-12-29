//! Binary distribution: `GET|HEAD /download/{name}` serves regular files that sit directly in the
//! configured directory, and `GET /download/` (or `/downloads.json`) lists them. The directory
//! root holds the harness's files, the `ide/` subdirectory the IDE's; the requesting product (its
//! `User-Agent`) picks the listing and the first place a file is looked for, the other product's
//! directory is the fallback, so a browser link to a file of the other edition still works.
//!
//! Files are streamed by `tower-http` (Range for resume, `Last-Modified` / `If-Modified-Since`;
//! it has no ETag). The relay's frame rate limits do not apply; the per-address connection cap
//! does, as a separate counter (a download does not use up a WebSocket seat or vice versa).

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::extract::{ConnectInfo, Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;
use tower_http::services::ServeFile;

use crate::product::Product;
use crate::proxy::{forwarded_for, rate_limit_key};
use crate::server::App;

/// Entries the listing keeps (sorted by name; the rest are not advertised, still downloadable).
const MAX_ENTRIES: usize = 256;
/// Directory entries one scan looks at, so a huge directory cannot stall a refresh.
const MAX_SCAN: usize = 1024;
/// A `.sha256` file is `<hex>  <name>`; never read more than this.
const SHA_FILE_CAP: u64 = 512;
/// A directory modified more recently than this is rescanned every time: a second change inside
/// the filesystem's timestamp granularity would otherwise go unseen (the "racy timestamp" case).
const SETTLE: Duration = Duration::from_secs(2);

/// The IDE's files, under the downloads directory.
const IDE_DIR: &str = "ide";
/// Nightly harness builds, under the downloads directory (separate cache & cap from stable).
const NIGHTLY_DIR: &str = "nightly";

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`.
pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=128).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    /// Lowercase hex, from the matching `<name>.sha256` file when there is one.
    pub sha256: Option<String>,
}

#[derive(Serialize)]
struct Listing<'a> {
    files: &'a [Entry],
}

/// A listing and the directory mtime it was built for.
type Cached = Option<(SystemTime, Arc<[Entry]>)>;

type PerIp = Arc<StdMutex<HashMap<IpAddr, usize>>>;

/// One in-flight download of one address; freed when the response body is dropped.
struct Slot {
    ip: IpAddr,
    per_ip: PerIp,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut m = self.per_ip.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.ip);
            }
        }
    }
}

pub struct Downloads {
    dir: PathBuf,
    max_per_ip: usize,
    /// Per product (indexed by [`Product::slot`]): the listing and the directory mtime it was
    /// built for.
    cache: [Mutex<Cached>; 2],
    cache_nightly: Mutex<Cached>,
    per_ip: PerIp,
}

impl Downloads {
    pub fn new(dir: PathBuf, max_per_ip: usize) -> Self {
        Self {
            dir,
            max_per_ip,
            cache: [Mutex::new(None), Mutex::new(None)],
            cache_nightly: Mutex::new(None),
            per_ip: PerIp::default(),
        }
    }

    /// Where `product`'s files live.
    fn dir_of(&self, product: Product) -> PathBuf {
        match product {
            Product::Harness => self.dir.clone(),
            Product::Ide => self.dir.join(IDE_DIR),
        }
    }

    fn nightly_dir(&self) -> PathBuf {
        self.dir.join(NIGHTLY_DIR)
    }

    async fn locate_nightly(&self, name: &str) -> Option<PathBuf> {
        let path = self.nightly_dir().join(name);
        tokio::fs::symlink_metadata(&path)
            .await
            .is_ok_and(|md| md.is_file())
            .then_some(path)
    }

    pub async fn listing_nightly(&self) -> io::Result<Arc<[Entry]>> {
        let dir = self.nightly_dir();
        let mtime = match tokio::fs::metadata(&dir).await {
            Ok(md) => md.modified()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Arc::from([])),
            Err(e) => return Err(e),
        };
        let mut cache = self.cache_nightly.lock().await;
        if let Some((m, l)) = &*cache
            && *m == mtime
        {
            return Ok(Arc::clone(l));
        }
        let fresh: Arc<[Entry]> = scan(&dir).await?.into();
        let settled = mtime.elapsed().is_ok_and(|age| age >= SETTLE);
        *cache = settled.then(|| (mtime, Arc::clone(&fresh)));
        Ok(fresh)
    }

    /// The regular file `name` of `product`, else of the other product.
    async fn locate(&self, name: &str, product: Product) -> Option<PathBuf> {
        for p in [product, product.other()] {
            let path = self.dir_of(p).join(name);
            // `symlink_metadata`: a symlink is not served.
            if tokio::fs::symlink_metadata(&path)
                .await
                .is_ok_and(|md| md.is_file())
            {
                return Some(path);
            }
        }
        None
    }

    fn acquire(&self, ip: IpAddr) -> Option<Slot> {
        let key = rate_limit_key(ip);
        let mut m = self.per_ip.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(key).or_default();
        if *n >= self.max_per_ip {
            return None;
        }
        *n += 1;
        Some(Slot {
            ip: key,
            per_ip: Arc::clone(&self.per_ip),
        })
    }

    /// `product`'s files, rescanned only when its directory's mtime changed. Replace files by
    /// rename: rewriting one in place does not touch the directory and is not noticed. A missing
    /// `ide/` directory is an empty listing (nothing published yet), a missing root an error.
    pub async fn listing(&self, product: Product) -> io::Result<Arc<[Entry]>> {
        let dir = self.dir_of(product);
        let mtime = match tokio::fs::metadata(&dir).await {
            Ok(md) => md.modified()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound && product == Product::Ide => {
                return Ok(Arc::from([]));
            }
            Err(e) => return Err(e),
        };
        let mut cache = self.cache[product.slot()].lock().await;
        if let Some((m, l)) = &*cache
            && *m == mtime
        {
            return Ok(Arc::clone(l));
        }
        let fresh: Arc<[Entry]> = scan(&dir).await?.into();
        let settled = mtime.elapsed().is_ok_and(|age| age >= SETTLE);
        *cache = settled.then(|| (mtime, Arc::clone(&fresh)));
        Ok(fresh)
    }
}

/// The regular files directly in `dir`, with the digests their `.sha256` files hold.
async fn scan(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut rd = tokio::fs::read_dir(dir).await?;
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut seen = 0;
    while let Some(e) = rd.next_entry().await? {
        seen += 1;
        if seen > MAX_SCAN {
            break;
        }
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !valid_name(&name) {
            continue;
        }
        // `symlink_metadata`: a symlink is not a regular file here, so never listed or served.
        if let Ok(md) = tokio::fs::symlink_metadata(e.path()).await
            && md.is_file()
        {
            files.push((name, md.len()));
        }
    }
    files.sort();
    let names: HashSet<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    let mut out = Vec::new();
    for (name, size) in files.iter().take(MAX_ENTRIES) {
        let sha_name = format!("{name}.sha256");
        let sha256 = if names.contains(sha_name.as_str()) {
            read_sha(&dir.join(sha_name)).await
        } else {
            None
        };
        out.push(Entry {
            name: name.clone(),
            size: *size,
            sha256,
        });
    }
    Ok(out)
}

/// The first token of a `sha256sum`-style file, if it is a 64-digit hex string.
async fn read_sha(path: &Path) -> Option<String> {
    let mut buf = String::new();
    let f = tokio::fs::File::open(path).await.ok()?;
    f.take(SHA_FILE_CAP).read_to_string(&mut buf).await.ok()?;
    let tok = buf.split_whitespace().next()?;
    (tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit())).then(|| tok.to_lowercase())
}

pub async fn listing(State(app): State<App>, headers: HeaderMap) -> Response {
    let Some(dl) = &app.downloads else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match dl.listing(Product::from_headers(&headers)).await {
        Ok(files) => {
            let body = serde_json::to_vec(&Listing { files: &files }).unwrap_or_default();
            (
                [
                    (header::CONTENT_TYPE, "application/json"),
                    (header::CACHE_CONTROL, "public, max-age=60"),
                    (header::VARY, "User-Agent"),
                ],
                body,
            )
                .into_response()
        }
        Err(e) => {
            log::warn!("download listing: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /install.sh`: the installer served from the binary, so it always matches this relay.
pub async fn install_script() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        include_str!("install.sh"),
    )
}

/// `GET /install.ps1`: the Windows installer, served like `install.sh`.
pub async fn install_script_ps() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        include_str!("install.ps1"),
    )
}

pub async fn listing_nightly(State(app): State<App>) -> Response {
    let Some(dl) = &app.downloads else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match dl.listing_nightly().await {
        Ok(files) => {
            let body = serde_json::to_vec(&Listing { files: &files }).unwrap_or_default();
            (
                [
                    (header::CONTENT_TYPE, "application/json"),
                    (header::CACHE_CONTROL, "public, max-age=60"),
                ],
                body,
            )
                .into_response()
        }
        Err(e) => {
            log::warn!("nightly download listing: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub async fn file_nightly(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(name): UrlPath<String>,
    req: Request,
) -> Response {
    let Some(dl) = &app.downloads else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !valid_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(path) = dl.locate_nightly(&name).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    let Some(slot) = dl.acquire(ip) else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many downloads\n").into_response();
    };
    let res = ServeFile::new(&path)
        .ignore_multi_range_requests(true)
        .try_call(req)
        .await;
    let mut res = match res {
        Ok(r) => r.map(Body::new),
        Err(e) => {
            log::warn!("nightly download {name}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let ok = res.status().is_success();
    let h = res.headers_mut();
    if ok {
        let ctype = if name.ends_with(".sha256") {
            "text/plain; charset=utf-8"
        } else if name.ends_with(".apk") {
            "application/vnd.android.package-archive"
        } else {
            "application/octet-stream"
        };
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ctype));
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res.map(|body| {
        Body::from_stream(body.into_data_stream().map(move |chunk| {
            let _held = &slot;
            chunk
        }))
    })
}

pub async fn file(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(name): UrlPath<String>,
    req: Request,
) -> Response {
    let Some(dl) = &app.downloads else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !valid_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(path) = dl.locate(&name, Product::from_headers(&headers)).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    let Some(slot) = dl.acquire(ip) else {
        return (StatusCode::TOO_MANY_REQUESTS, "too many downloads\n").into_response();
    };
    let res = ServeFile::new(&path)
        .ignore_multi_range_requests(true)
        .try_call(req)
        .await;
    let mut res = match res {
        Ok(r) => r.map(Body::new),
        Err(e) => {
            log::warn!("download {name}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let ok = res.status().is_success();
    let h = res.headers_mut();
    if ok {
        let ctype = if name.ends_with(".sha256") {
            "text/plain; charset=utf-8"
        } else if name.ends_with(".apk") {
            "application/vnd.android.package-archive"
        } else {
            "application/octet-stream"
        };
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ctype));
        // `valid_name` leaves only characters that need no quoting.
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Which directory answers depends on the product.
    h.insert(header::VARY, HeaderValue::from_static("User-Agent"));
    // The slot rides in the body stream and is freed when the transfer ends or the client leaves.
    res.map(|body| {
        Body::from_stream(body.into_data_stream().map(move |chunk| {
            let _held = &slot;
            chunk
        }))
    })
}
