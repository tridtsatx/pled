//! Only platform operations cross JNI. Notifications never receive daemon text or identifiers.

use pled_harness_remote_client::{IdentityCipher, PairingCode, code_in};
use tokio::sync::oneshot;

use crate::pairing::PairIssue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Permission,
    Question,
}

/// Probe result for the Termux backend (spec §6.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TermuxProbe {
    pub installed: bool,
    pub version: Option<String>,
    pub play_store: bool,
    pub run_command_granted: bool,
}

/// Probe result for the Shizuku backend (spec §6.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShizukuProbe {
    pub installed: bool,
    pub alive: bool,
    pub permission_granted: bool,
    pub uid: Option<u32>,
}

/// Combined availability snapshot for local Android daemon backends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackendProbe {
    pub termux: TermuxProbe,
    pub shizuku: ShizukuProbe,
}

impl BackendProbe {
    /// Parses the newline-delimited `key=value` string returned by `MainActivity.probeBackends()`.
    pub fn parse_key_value(payload: &str) -> Self {
        let mut probe = Self::default();
        for line in payload.lines() {
            let Some((key, raw_value)) = line.split_once('=') else {
                continue;
            };
            let value = decode_value(raw_value);
            match key.trim() {
                "termux_installed" => probe.termux.installed = value == "1" || value == "true",
                "termux_version" if !value.is_empty() => probe.termux.version = Some(value),
                "termux_play_store" => probe.termux.play_store = value == "1" || value == "true",
                "termux_run_command_granted" => {
                    probe.termux.run_command_granted = value == "1" || value == "true"
                }
                "shizuku_installed" => probe.shizuku.installed = value == "1" || value == "true",
                "shizuku_alive" => probe.shizuku.alive = value == "1" || value == "true",
                "shizuku_permission_granted" => {
                    probe.shizuku.permission_granted = value == "1" || value == "true"
                }
                "shizuku_uid" => probe.shizuku.uid = value.parse::<u32>().ok(),
                _ => {}
            }
        }
        probe
    }
}

/// Result returned privately over `PendingIntent` (Termux) or Binder IPC (Shizuku).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DaemonLaunchResult {
    pub ok: bool,
    pub port: Option<u16>,
    pub pairing_code: Option<String>,
    pub uid: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}

impl DaemonLaunchResult {
    /// Parses the newline-delimited `key=value` payload emitted by `MainActivity`.
    /// When `code=` is omitted (e.g. Termux `pled remote pair --local --json`), attempts to
    /// extract a valid `pled://pair/...` link from `stdout`.
    pub fn parse_key_value(payload: &str) -> Self {
        let mut result = Self::default();
        for line in payload.lines() {
            let Some((key, raw_value)) = line.split_once('=') else {
                continue;
            };
            let value = decode_value(raw_value);
            match key.trim() {
                "ok" => result.ok = value == "1" || value == "true",
                "port" => result.port = value.parse::<u16>().ok().filter(|p| *p > 0),
                "code" if !value.is_empty() => result.pairing_code = Some(value),
                "uid" => result.uid = value.parse::<u32>().ok(),
                "exit_code" => result.exit_code = value.parse::<i32>().ok(),
                "stdout" => result.stdout = value,
                "stderr" => result.stderr = value,
                "error" if !value.is_empty() => result.error = Some(value),
                _ => {}
            }
        }
        if result.pairing_code.is_none() && !result.stdout.is_empty() {
            let candidate = code_in(&result.stdout);
            if PairingCode::parse(&candidate).is_ok() {
                result.pairing_code = Some(candidate);
            }
        }
        result
    }
}

/// Decodes backslash escapes produced by `MainActivity.encodeValue`.
pub fn decode_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Allows only `http://` and `https://` URLs with a non-empty host before handing to the OS browser.
pub fn validate_browser_url(url: &str) -> Result<&str, &'static str> {
    let trimmed = url.trim();
    let rest = if trimmed
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        &trimmed[8..]
    } else if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        &trimmed[7..]
    } else {
        return Err("browser URL must use http:// or https://");
    };
    if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('#') {
        return Err("browser URL has no host");
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("browser URL contains whitespace or control characters");
    }
    Ok(trimmed)
}

pub trait Phone: IdentityCipher + Send + Sync {
    fn scan(&self) -> oneshot::Receiver<Option<String>>;
    fn scan_label(&self) -> String;
    fn pairing_error(&self, issue: PairIssue) -> String;
    /// Clears the shared Android Keystore AES-256-GCM key ONLY when `remaining_hosts == 0`.
    fn clear_key(&self, remaining_hosts: usize) -> Result<(), String>;
    fn monitor(&self, enabled: bool);
    fn monitoring(&self) -> bool;
    fn alert(&self, prompt: Prompt);
    fn probe_backends(&self) -> BackendProbe;
    fn launch_termux_daemon(
        &self,
        port: u16,
        start_pair: bool,
    ) -> oneshot::Receiver<DaemonLaunchResult>;
    fn request_termux_permission(&self);
    fn open_termux(&self) -> bool;
    fn start_shizuku_daemon(&self) -> oneshot::Receiver<DaemonLaunchResult>;
    /// Opens an `http://` or `https://` URL in the phone browser; rejects all other schemes.
    fn open_browser(&self, url: &str) -> bool;
    /// Consumes a pending `pled://pair/...` URI captured in `onCreate` / `onNewIntent`.
    fn pending_deep_link(&self) -> Option<String>;
}

/// Host-side mock `Phone` implementation for unit tests.
#[cfg(test)]
pub mod mock {
    use std::sync::Mutex;

    use super::*;

    pub struct MockPhone {
        pub probe: Mutex<BackendProbe>,
        pub clear_calls: Mutex<Vec<usize>>,
        pub opened_urls: Mutex<Vec<String>>,
        pub deep_link: Mutex<Option<String>>,
        pub termux_result: Mutex<Option<DaemonLaunchResult>>,
        pub shizuku_result: Mutex<Option<DaemonLaunchResult>>,
        pub termux_permission_requests: Mutex<usize>,
        pub termux_opens: Mutex<usize>,
        pub monitored: Mutex<bool>,
    }

    impl Default for MockPhone {
        fn default() -> Self {
            Self {
                probe: Mutex::new(BackendProbe::default()),
                clear_calls: Mutex::new(Vec::new()),
                opened_urls: Mutex::new(Vec::new()),
                deep_link: Mutex::new(None),
                termux_result: Mutex::new(None),
                shizuku_result: Mutex::new(None),
                termux_permission_requests: Mutex::new(0),
                termux_opens: Mutex::new(0),
                monitored: Mutex::new(false),
            }
        }
    }

    impl IdentityCipher for MockPhone {
        fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
            Ok(bytes.to_vec())
        }

        fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
            Ok(bytes.to_vec())
        }
    }

    impl Phone for MockPhone {
        fn scan(&self) -> oneshot::Receiver<Option<String>> {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(None);
            rx
        }

        fn scan_label(&self) -> String {
            "Scan QR code".to_string()
        }

        fn pairing_error(&self, issue: PairIssue) -> String {
            format!("{issue:?}")
        }

        fn clear_key(&self, remaining_hosts: usize) -> Result<(), String> {
            self.clear_calls.lock().unwrap().push(remaining_hosts);
            if remaining_hosts > 0 {
                return Err("refused to clear shared key while hosts remain".to_string());
            }
            Ok(())
        }

        fn monitor(&self, enabled: bool) {
            *self.monitored.lock().unwrap() = enabled;
        }

        fn monitoring(&self) -> bool {
            *self.monitored.lock().unwrap()
        }

        fn alert(&self, _prompt: Prompt) {}

        fn probe_backends(&self) -> BackendProbe {
            self.probe.lock().unwrap().clone()
        }

        fn launch_termux_daemon(
            &self,
            _port: u16,
            _start_pair: bool,
        ) -> oneshot::Receiver<DaemonLaunchResult> {
            let (tx, rx) = oneshot::channel();
            let result = self
                .termux_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_default();
            let _ = tx.send(result);
            rx
        }

        fn request_termux_permission(&self) {
            *self.termux_permission_requests.lock().unwrap() += 1;
        }

        fn open_termux(&self) -> bool {
            *self.termux_opens.lock().unwrap() += 1;
            true
        }

        fn start_shizuku_daemon(&self) -> oneshot::Receiver<DaemonLaunchResult> {
            let (tx, rx) = oneshot::channel();
            let result = self
                .shizuku_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_default();
            let _ = tx.send(result);
            rx
        }

        fn open_browser(&self, url: &str) -> bool {
            let Ok(valid) = validate_browser_url(url) else {
                return false;
            };
            self.opened_urls.lock().unwrap().push(valid.to_string());
            true
        }

        fn pending_deep_link(&self) -> Option<String> {
            self.deep_link.lock().unwrap().take()
        }
    }
}
