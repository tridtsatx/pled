//! The HTTP side: `POST /v1/telemetry/{id}` with a report and `DELETE` of everything
//! stored under an id, through Pled Harness's own client (its proxy and DNS policy).

use std::time::Duration;

use pled_harness_net::{HttpClient, ProxySetting};
use pled_harness_telemetry_wire::{
    Alive, BugReport, FeedbackReport, Report, ReportReceipt, valid_alive_token, valid_id,
};
use url::Url;

use crate::bugreport_privacy::{
    AuditContext, PrivacyViolation, verify_bug_report, verify_feedback,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("telemetry has no id yet")]
    NoId,
    #[error("telemetry.url is not usable: {0}")]
    BadUrl(String),
    #[error("the report is not valid: {0}")]
    BadReport(String),
    #[error("cannot reach the telemetry server: {0}")]
    Http(String),
    #[error("the telemetry server answered {0}")]
    Status(u16),
    #[error("cannot store telemetry state: {0}")]
    Io(#[from] std::io::Error),
    #[error("telemetry is off")]
    Off,
    #[error("privacy check blocked the report: {0}")]
    Privacy(#[from] PrivacyViolation),
}

/// The base URL, checked: `https`, or `http` to this machine (tests, a local server).
pub fn base_url(raw: &str) -> Result<Url, SendError> {
    let url = Url::parse(raw.trim()).map_err(|e| SendError::BadUrl(e.to_string()))?;
    let loopback = match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name == "localhost",
        None => false,
    };
    let local_http = url.scheme() == "http" && loopback;
    if url.scheme() != "https" && !local_http {
        return Err(SendError::BadUrl("only https is allowed".to_string()));
    }
    if url.host_str().is_none() {
        return Err(SendError::BadUrl("no host".to_string()));
    }
    Ok(url)
}

fn join(base: &str, path: &str) -> Result<String, SendError> {
    let base = base_url(base)?;
    Ok(format!("{}{path}", base.as_str().trim_end_matches('/')))
}

/// `{base}/v1/telemetry/{id}`: where reports go and where they are deleted.
pub fn api_url(base: &str, id: &str) -> Result<String, SendError> {
    if !valid_id(id) {
        return Err(SendError::NoId);
    }
    join(base, &format!("/v1/telemetry/{id}"))
}

/// `{base}/telemetry/{id}`: the user's page.
pub fn page_url(base: &str, id: &str) -> Option<String> {
    valid_id(id)
        .then(|| join(base, &format!("/telemetry/{id}")).ok())
        .flatten()
}

fn client(proxy: Option<&str>, heartbeat: bool) -> Result<HttpClient, SendError> {
    let setting = ProxySetting::resolve(None, proxy).unwrap_or_else(|err| {
        log::warn!("telemetry: ignoring the proxy setting: {err}");
        ProxySetting::Inherit
    });
    HttpClient::build(&setting, move |b| {
        let b = b.connect_timeout(CONNECT_TIMEOUT).timeout(REQUEST_TIMEOUT);
        if heartbeat {
            b.redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
        } else {
            b.user_agent(pled_harness_types::user_agent())
        }
    })
    .map_err(|e| SendError::Http(e.to_string()))
}

pub async fn post(
    base: &str,
    proxy: Option<&str>,
    id: &str,
    report: &Report,
) -> Result<(), SendError> {
    let url = api_url(base, id)?;
    let body = serde_json::to_vec(report).map_err(|e| SendError::BadReport(e.to_string()))?;
    let response = client(proxy, false)?
        .post(&url)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| SendError::Http(e.without_url().to_string()))?;
    ok(response.status())
}

/// `POST {base}/v1/alive` with today's heartbeat token.
pub async fn post_alive(base: &str, proxy: Option<&str>, token: &str) -> Result<(), SendError> {
    if !valid_alive_token(token) {
        return Err(SendError::BadReport("bad heartbeat token".to_string()));
    }
    let url = join(base, "/v1/alive")?;
    let body = serde_json::to_vec(&Alive {
        token: token.to_string(),
    })
    .map_err(|e| SendError::BadReport(e.to_string()))?;
    let response = client(proxy, true)?
        .post(&url)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| SendError::Http(e.without_url().to_string()))?;
    ok(response.status())
}

pub async fn delete(base: &str, proxy: Option<&str>, id: &str) -> Result<(), SendError> {
    let url = api_url(base, id)?;
    let response = client(proxy, false)?
        .request(reqwest::Method::DELETE, &url)
        .send()
        .await
        .map_err(|e| SendError::Http(e.without_url().to_string()))?;
    ok(response.status())
}

/// `POST {base}/v1/bugreport` after unconditionally running [`verify_bug_report`].
pub async fn post_bug_report(
    base: &str,
    proxy: Option<&str>,
    report: &BugReport,
    ctx: &AuditContext,
) -> Result<ReportReceipt, SendError> {
    verify_bug_report(report, ctx)?;
    let url = join(base, "/v1/bugreport")?;
    let body = serde_json::to_vec(report).map_err(|e| SendError::BadReport(e.to_string()))?;
    post_report_json(&url, proxy, body, &report.report_id).await
}

/// `POST {base}/v1/feedback` after unconditionally running [`verify_feedback`].
pub async fn post_feedback(
    base: &str,
    proxy: Option<&str>,
    report: &FeedbackReport,
    ctx: &AuditContext,
) -> Result<ReportReceipt, SendError> {
    verify_feedback(report, ctx)?;
    let url = join(base, "/v1/feedback")?;
    let body = serde_json::to_vec(report).map_err(|e| SendError::BadReport(e.to_string()))?;
    post_report_json(&url, proxy, body, &report.report_id).await
}

async fn post_report_json(
    url: &str,
    proxy: Option<&str>,
    body: Vec<u8>,
    fallback_id: &str,
) -> Result<ReportReceipt, SendError> {
    let response = client(proxy, true)?
        .post(url)
        .header("content-type", "application/json")
        .header("user-agent", pled_harness_types::user_agent())
        .body(body)
        .send()
        .await
        .map_err(|e| SendError::Http(e.without_url().to_string()))?;
    let status = response.status();
    ok(status)?;
    if status.as_u16() == 204 {
        return Ok(ReportReceipt {
            id: fallback_id.to_owned(),
        });
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| SendError::Http(e.without_url().to_string()))?;
    if bytes.is_empty() {
        return Ok(ReportReceipt {
            id: fallback_id.to_owned(),
        });
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        SendError::BadReport("server returned an unexpected report receipt".to_owned())
    })
}

fn ok(status: impl Into<u16>) -> Result<(), SendError> {
    let code = status.into();
    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(SendError::Status(code))
    }
}
