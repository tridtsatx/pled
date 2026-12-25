//! Anonymous bug-report and feedback ingestion endpoints (`POST /v1/bugreport`,
//! `POST /v1/feedback`). Active whenever `--telemetry-dir` is configured; stores bounded JSONL
//! under `<telemetry_dir>/reports/` without client IP addresses, headers, or log contents.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pled_harness_telemetry_wire::{
    BugReport, FeedbackReport, MAX_BUG_REPORT_BYTES, MAX_FEEDBACK_BYTES, ReportReceipt,
    contains_obvious_secret,
};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::post_limit::PostLimit;
use crate::product::Product;
use crate::server::App;
use crate::telemetry::is_json;

const POSTS_PER_WINDOW: u32 = 10;
const MAX_ENTRIES: usize = 10_000;
const MAX_STORE_BYTES: u64 = 64 << 20;
const RETENTION_SECS: u64 = 180 * 24 * 3600;
const BUGREPORTS_FILE: &str = "bugreports.jsonl";
const FEEDBACK_FILE: &str = "feedback.jsonl";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredBugReport {
    pub received: u64,
    #[serde(default)]
    pub product: Product,
    pub report: BugReport,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredFeedback {
    pub received: u64,
    #[serde(default)]
    pub product: Product,
    pub report: FeedbackReport,
}

struct StoredLine {
    received: u64,
    text: String,
}

pub(crate) struct Reports {
    dir: PathBuf,
    bug_lock: Mutex<()>,
    feedback_lock: Mutex<()>,
    bug_limit: PostLimit,
    feedback_limit: PostLimit,
}

impl Reports {
    pub(crate) fn new(telemetry_dir: PathBuf) -> Self {
        Self {
            dir: telemetry_dir.join("reports"),
            bug_lock: Mutex::new(()),
            feedback_lock: Mutex::new(()),
            bug_limit: PostLimit::new(POSTS_PER_WINDOW),
            feedback_limit: PostLimit::new(POSTS_PER_WINDOW),
        }
    }

    async fn append_line(
        &self,
        file_name: &str,
        lock: &Mutex<()>,
        now: u64,
        text: String,
    ) -> io::Result<()> {
        let _guard = lock.lock().await;
        tokio::fs::create_dir_all(&self.dir).await?;
        let path = self.dir.join(file_name);
        let needs_rewrite = match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) if !meta.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "reports target is not a regular file",
                ));
            }
            Ok(meta) => meta.len().saturating_add(text.len() as u64 + 1) > MAX_STORE_BYTES,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(err),
        };
        if needs_rewrite {
            let mut lines = load_lines(&path).await?;
            lines.push(StoredLine {
                received: now,
                text,
            });
            trim_lines(&mut lines, now);
            write_lines_atomic(&path, &lines).await
        } else {
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .await?;
            file.write_all(format!("{text}\n").as_bytes()).await?;
            file.flush().await
        }
    }
}

async fn load_lines(path: &PathBuf) -> io::Result<Vec<StoredLine>> {
    #[derive(Deserialize)]
    struct Head {
        received: u64,
    }

    let bytes = match tokio::fs::read(path).await {
        Ok(b) => b,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut lines = Vec::new();
    for raw in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        if let Ok(text) = std::str::from_utf8(raw)
            && let Ok(head) = serde_json::from_str::<Head>(text)
        {
            lines.push(StoredLine {
                received: head.received,
                text: text.to_owned(),
            });
        }
    }
    Ok(lines)
}

fn trim_lines(lines: &mut Vec<StoredLine>, now: u64) {
    lines.retain(|line| line.received.saturating_add(RETENTION_SECS) >= now);
    let mut drop_count = lines.len().saturating_sub(MAX_ENTRIES);
    let mut bytes: u64 = lines
        .iter()
        .skip(drop_count)
        .map(|l| l.text.len() as u64 + 1)
        .sum();
    for line in lines.iter().skip(drop_count) {
        if bytes <= MAX_STORE_BYTES {
            break;
        }
        bytes = bytes.saturating_sub(line.text.len() as u64 + 1);
        drop_count += 1;
    }
    drop_count = drop_count.min(lines.len().saturating_sub(1));
    lines.drain(..drop_count);
}

async fn write_lines_atomic(path: &std::path::Path, lines: &[StoredLine]) -> io::Result<()> {
    let mut buf = String::with_capacity(lines.iter().map(|l| l.text.len() + 1).sum());
    for line in lines {
        buf.push_str(&line.text);
        buf.push('\n');
    }
    let tmp = path.with_extension("jsonl.tmp");
    tokio::fs::write(&tmp, buf).await?;
    tokio::fs::rename(&tmp, path).await
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn plain(status: StatusCode, msg: &'static str) -> Response {
    (status, msg).into_response()
}

fn receipt(id: String) -> Response {
    let body = serde_json::to_vec(&ReportReceipt { id }).unwrap_or_default();
    (
        StatusCode::CREATED,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

pub(crate) async fn post_bug_report(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(reports) = &app.reports else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = crate::proxy::forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    if !reports.bug_limit.allow(ip, Instant::now()) {
        return plain(StatusCode::TOO_MANY_REQUESTS, "too many bug reports\n");
    }
    if !is_json(&headers) {
        return plain(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content type must be application/json\n",
        );
    }
    let Ok(bytes) = axum::body::to_bytes(body, MAX_BUG_REPORT_BYTES).await else {
        return plain(StatusCode::PAYLOAD_TOO_LARGE, "report too large\n");
    };
    let Ok(raw_text) = std::str::from_utf8(&bytes) else {
        return plain(StatusCode::BAD_REQUEST, "report must be valid UTF-8\n");
    };
    if contains_obvious_secret(raw_text) {
        return plain(
            StatusCode::UNPROCESSABLE_ENTITY,
            "report contains sensitive pattern\n",
        );
    }
    let Ok(report) = serde_json::from_slice::<BugReport>(&bytes) else {
        return plain(StatusCode::UNPROCESSABLE_ENTITY, "not a bug report\n");
    };
    if report.check().is_err() {
        return plain(
            StatusCode::UNPROCESSABLE_ENTITY,
            "bug report breaks schema limits\n",
        );
    }
    let now = unix_now();
    let stored = StoredBugReport {
        received: now,
        product: Product::from_headers(&headers),
        report: report.clone(),
    };
    let Ok(line) = serde_json::to_string(&stored) else {
        return plain(StatusCode::INTERNAL_SERVER_ERROR, "storage error\n");
    };
    match reports
        .append_line(BUGREPORTS_FILE, &reports.bug_lock, now, line)
        .await
    {
        Ok(()) => receipt(report.report_id),
        Err(err) => {
            log::warn!("bugreport store failed: {err}");
            plain(StatusCode::INTERNAL_SERVER_ERROR, "storage error\n")
        }
    }
}

pub(crate) async fn post_feedback(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(reports) = &app.reports else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = crate::proxy::forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    if !reports.feedback_limit.allow(ip, Instant::now()) {
        return plain(StatusCode::TOO_MANY_REQUESTS, "too many feedback entries\n");
    }
    if !is_json(&headers) {
        return plain(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content type must be application/json\n",
        );
    }
    let Ok(bytes) = axum::body::to_bytes(body, MAX_FEEDBACK_BYTES).await else {
        return plain(StatusCode::PAYLOAD_TOO_LARGE, "feedback too large\n");
    };
    let Ok(raw_text) = std::str::from_utf8(&bytes) else {
        return plain(StatusCode::BAD_REQUEST, "feedback must be valid UTF-8\n");
    };
    if contains_obvious_secret(raw_text) {
        return plain(
            StatusCode::UNPROCESSABLE_ENTITY,
            "report contains sensitive pattern\n",
        );
    }
    let Ok(report) = serde_json::from_slice::<FeedbackReport>(&bytes) else {
        return plain(StatusCode::UNPROCESSABLE_ENTITY, "not a feedback report\n");
    };
    if report.check().is_err() {
        return plain(
            StatusCode::UNPROCESSABLE_ENTITY,
            "feedback breaks schema limits\n",
        );
    }
    let now = unix_now();
    let stored = StoredFeedback {
        received: now,
        product: Product::from_headers(&headers),
        report: report.clone(),
    };
    let Ok(line) = serde_json::to_string(&stored) else {
        return plain(StatusCode::INTERNAL_SERVER_ERROR, "storage error\n");
    };
    match reports
        .append_line(FEEDBACK_FILE, &reports.feedback_lock, now, line)
        .await
    {
        Ok(()) => receipt(report.report_id),
        Err(err) => {
            log::warn!("feedback store failed: {err}");
            plain(StatusCode::INTERNAL_SERVER_ERROR, "storage error\n")
        }
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod reports_tests;
