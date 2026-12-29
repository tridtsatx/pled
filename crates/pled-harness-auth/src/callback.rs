//! Ephemeral loopback HTTP OAuth callback server.

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{AuthError, Result};

/// Parsed parameters returned from an OAuth authorization redirect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallbackParams {
    /// Authorization code granted by the provider.
    pub code: Option<String>,
    /// State token returned by the provider (used for CSRF validation).
    pub state: Option<String>,
    /// Error code or message if the provider rejected or cancelled authorization.
    pub error: Option<String>,
}

impl CallbackParams {
    /// Check whether authorization succeeded (code present, no error).
    pub fn is_success(&self) -> bool {
        self.code.is_some() && self.error.is_none()
    }

    /// Extract the authorization code or convert an error into [`AuthError`].
    pub fn into_result(self) -> Result<String> {
        if let Some(err) = self.error {
            return Err(AuthError::Denied(err));
        }
        self.code
            .ok_or_else(|| AuthError::Callback("missing authorization code in callback".into()))
    }
}

/// Loopback HTTP listener for receiving OAuth callbacks.
pub struct CallbackListener {
    listener: tokio::net::TcpListener,
    port: u16,
}

impl CallbackListener {
    /// Return the TCP port bound by this listener.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Build a loopback redirect URI for this listener on the given path (e.g. `"/callback"`).
    pub fn redirect_uri(&self, path: &str) -> String {
        let normalized = if path.starts_with('/') {
            path
        } else {
            &format!("/{path}")
        };
        format!("http://127.0.0.1:{}{normalized}", self.port)
    }

    /// Accept HTTP requests until a non-`/favicon.ico` callback request arrives,
    /// parse the query string, and reply with a self-contained HTML page.
    ///
    /// Browser requests for `/favicon.ico` receive `204 No Content` and are skipped
    /// so they do not abort the OAuth callback flow.
    /// The request's `state` parameter must match `expected_state`. If it does not,
    /// a failure page is served and [`AuthError::Callback`] is returned.
    /// If `timeout` expires before a callback request is handled, returns [`AuthError::Callback`].
    pub async fn wait(self, timeout: Duration, expected_state: &str) -> Result<CallbackParams> {
        tokio::time::timeout(timeout, self.wait_inner(expected_state))
            .await
            .map_err(|_| {
                AuthError::Callback(format!(
                    "timed out waiting for OAuth callback after {timeout:?}"
                ))
            })?
    }

    async fn wait_inner(self, expected_state: &str) -> Result<CallbackParams> {
        const MAX_IGNORED_REQUESTS: usize = 32;
        let mut ignored = 0usize;

        let (mut stream, code, state, error) = loop {
            let (mut stream, _) = self.listener.accept().await.map_err(AuthError::Io)?;

            // Read the HTTP request until headers are terminated (\r\n\r\n or \n\n)
            let mut buf = Vec::with_capacity(2048);
            let mut chunk = [0u8; 1024];

            while !buf.windows(4).any(|w| w == b"\r\n\r\n") && !buf.windows(2).any(|w| w == b"\n\n")
            {
                let n = stream.read(&mut chunk).await.map_err(AuthError::Io)?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 16 * 1024 {
                    break;
                }
            }

            let text = String::from_utf8_lossy(&buf);
            let first_line = text.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let _method = parts.next();
            let target = parts.next().unwrap_or("/");
            let (path, query_string) = target.split_once('?').unwrap_or((target, ""));

            if path == "/favicon.ico" {
                let response =
                    "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
                ignored += 1;
                if ignored >= MAX_IGNORED_REQUESTS {
                    return Err(AuthError::Callback(
                        "too many ignored /favicon.ico requests waiting for OAuth callback".into(),
                    ));
                }
                continue;
            }

            let mut code = None;
            let mut state = None;
            let mut error = None;

            for (k, v) in url::form_urlencoded::parse(query_string.as_bytes()) {
                match k.as_ref() {
                    "code" => code = Some(v.into_owned()),
                    "state" => state = Some(v.into_owned()),
                    "error" => error = Some(v.into_owned()),
                    _ => {}
                }
            }

            break (stream, code, state, error);
        };

        // Validate state
        if state.as_deref() != Some(expected_state) {
            let html = render_callback_html(
                false,
                "Authorization Failed",
                "State mismatch. For security reasons, the authorization request was rejected.",
            );
            let response = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            let _ = stream.shutdown().await;

            return Err(AuthError::Callback(format!(
                "OAuth state parameter mismatch: expected '{expected_state}', got '{:?}'",
                state.as_deref()
            )));
        }

        // State is valid: check for provider error vs success code
        if let Some(ref err) = error {
            let html = render_callback_html(
                false,
                "Authorization Failed",
                &format!(
                    "The authorization server returned an error: {err}. You may close this window."
                ),
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            let _ = stream.shutdown().await;

            return Ok(CallbackParams { code, state, error });
        }

        if code.is_some() {
            let html = render_callback_html(
                true,
                "Authorization Successful",
                "You can close this tab and return to Pled Harness.",
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            let _ = stream.shutdown().await;

            return Ok(CallbackParams { code, state, error });
        }

        // Neither code nor error was provided
        let html = render_callback_html(
            false,
            "Authorization Incomplete",
            "No authorization code or error parameter was received. You may close this window.",
        );
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;
        let _ = stream.shutdown().await;

        Ok(CallbackParams { code, state, error })
    }
}

/// How [`bind_callback_with`] handles binding a requested loopback port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortPolicy {
    /// Bind any ephemeral loopback port (`127.0.0.1:0`).
    Ephemeral,
    /// Try `port` first; if unavailable, fall back to an ephemeral port.
    PreferOrEphemeral(u16),
    /// Require `port` exclusively; fail with a clear error if busy instead of falling back.
    Exact(u16),
}

/// Bind a loopback callback server on `127.0.0.1` using an explicit [`PortPolicy`].
pub fn bind_callback_with(policy: PortPolicy) -> Result<CallbackListener> {
    let std_listener = match policy {
        PortPolicy::Ephemeral => std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| AuthError::Callback(format!("failed to bind loopback callback: {e}")))?,
        PortPolicy::PreferOrEphemeral(0) => std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| AuthError::Callback(format!("failed to bind loopback callback: {e}")))?,
        PortPolicy::PreferOrEphemeral(port) => {
            match std::net::TcpListener::bind(("127.0.0.1", port)) {
                Ok(listener) => listener,
                Err(err) => {
                    tracing::warn!(
                        port,
                        error = %err,
                        "preferred callback port unavailable, falling back to ephemeral port"
                    );
                    std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| {
                        AuthError::Callback(format!("failed to bind loopback callback: {e}"))
                    })?
                }
            }
        }
        PortPolicy::Exact(0) => {
            return Err(AuthError::Callback(
                "callback port must be non-zero for exact binding".to_string(),
            ));
        }
        PortPolicy::Exact(port) => {
            std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|err| {
                if err.kind() == std::io::ErrorKind::AddrInUse {
                    AuthError::Callback(format!(
                        "callback port {port} is busy — another sign-in may still be waiting"
                    ))
                } else {
                    AuthError::Callback(format!("failed to bind callback port {port}: {err}"))
                }
            })?
        }
    };

    std_listener
        .set_nonblocking(true)
        .map_err(|e| AuthError::Callback(format!("failed to set non-blocking: {e}")))?;

    let listener = tokio::net::TcpListener::from_std(std_listener)
        .map_err(|e| AuthError::Callback(format!("failed to register tokio listener: {e}")))?;

    let local_addr = listener
        .local_addr()
        .map_err(|e| AuthError::Callback(format!("failed to determine local addr: {e}")))?;

    Ok(CallbackListener {
        listener,
        port: local_addr.port(),
    })
}

/// Bind a loopback callback server on `127.0.0.1:port` (0 = ephemeral).
///
/// If `preferred_port` is `Some(port)` (and >0), attempts to bind to that port first.
/// If unavailable, falls back to an ephemeral port (0). Prefer [`bind_callback_with`]
/// to make port fallback an explicit per-flow choice.
pub fn bind_callback(preferred_port: Option<u16>) -> Result<CallbackListener> {
    let policy = match preferred_port {
        Some(port) if port > 0 => PortPolicy::PreferOrEphemeral(port),
        _ => PortPolicy::Ephemeral,
    };
    bind_callback_with(policy)
}

/// Minimal HTML escaping for text placed into the callback page (the
/// provider's `error` value comes from the query string).
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// The page the browser lands on after sign-in, in Pled Harness's neutral gray style
/// (same tokens as the GUI theme; follows the system light/dark preference).
fn render_callback_html(is_ok: bool, heading: &str, message: &str) -> String {
    let heading = html_escape(heading);
    let message = html_escape(message);
    let (state, icon) = if is_ok {
        ("ok", r#"<path d="M5 12.5l4.2 4.2L19 7"/>"#)
    } else {
        ("err", r#"<path d="M7 7l10 10M17 7L7 17"/>"#)
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{heading} · Pled Harness</title>
<style>
:root {{
  color-scheme: dark light;
  --bg: #161616; --card: #1a1a1a; --line: #262626; --line-strong: #363636;
  --fg: #d4d4d4; --fg-strong: #f0f0f0; --fg-dim: #8f8f8f; --fg-faint: #6f6f6f;
  --ok: #98c379; --err: #e46c6c;
}}
@media (prefers-color-scheme: light) {{
  :root {{
    --bg: #fafafa; --card: #ffffff; --line: #e4e4e4; --line-strong: #cfcfcf;
    --fg: #2b2b2b; --fg-strong: #111111; --fg-dim: #5f5f5f; --fg-faint: #8a8a8a;
    --ok: #3d7f2a; --err: #c0392f;
  }}
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0; min-height: 100vh; padding: 24px;
  display: grid; place-items: center;
  background: var(--bg); color: var(--fg);
  font: 14px/1.55 "IBM Plex Sans", "Inter", system-ui, -apple-system, "Segoe UI", sans-serif;
  -webkit-font-smoothing: antialiased;
}}
.card {{
  width: 100%; max-width: 400px;
  background: var(--card); border: 1px solid var(--line); border-radius: 6px;
  padding: 28px 28px 24px;
  animation: rise 220ms cubic-bezier(0.2, 0.8, 0.2, 1) both;
}}
.head {{ display: flex; align-items: center; gap: 12px; margin-bottom: 12px; }}
.mark {{
  flex: none; width: 28px; height: 28px; border-radius: 50%;
  display: grid; place-items: center;
  border: 1px solid var(--line-strong);
}}
.mark svg {{ width: 15px; height: 15px; fill: none; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }}
.ok svg {{ stroke: var(--ok); }}
.err svg {{ stroke: var(--err); }}
h1 {{ margin: 0; font-size: 15px; font-weight: 600; color: var(--fg-strong); letter-spacing: -0.005em; }}
p {{ margin: 0; color: var(--fg-dim); }}
.foot {{
  margin-top: 20px; padding-top: 14px; border-top: 1px solid var(--line);
  font: 12px/1 "JetBrains Mono", ui-monospace, "SFMono-Regular", Menlo, monospace;
  color: var(--fg-faint);
}}
@keyframes rise {{ from {{ opacity: 0; transform: translateY(4px); }} }}
@media (prefers-reduced-motion: reduce) {{ .card {{ animation: none; }} }}
</style>
</head>
<body>
<main class="card">
  <div class="head">
    <div class="mark {state}"><svg viewBox="0 0 24 24" aria-hidden="true">{icon}</svg></div>
    <h1>{heading}</h1>
  </div>
  <p>{message}</p>
  <div class="foot">Pled Harness</div>
</main>
</body>
</html>"#
    )
}

#[cfg(test)]
#[path = "callback_tests.rs"]
mod callback_tests;
