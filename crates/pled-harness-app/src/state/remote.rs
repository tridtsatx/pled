//! Remote control as the client holds it: the daemon's status, the open pairing offer,
//! and the text `/remote` prints into a terminal transcript.

use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{PairReadiness, RemotePairing, RemoteStatus, Request};

use super::ClientState;
use super::transcript::TranscriptRender;
use crate::qr::QrMatrix;

/// What `/remote` is waiting for before it can open a pairing offer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PairWait {
    #[default]
    Idle,
    /// Typed; the daemon's state decides what comes next.
    Asked,
    /// Remote control was off and has been switched on; waits for the relay link.
    TurnedOn,
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// Moves a waiting `/remote` on with what the daemon last reported and returns the
    /// requests to send: its status when none is known yet, the offer once the relay link
    /// is up. Remote control that is off is switched on first (the Settings switch's own
    /// write). Called when `/remote` is typed and after every status that arrives.
    pub fn drive_remote_pairing(&mut self) -> Vec<Request> {
        if self.remote_pair == PairWait::Idle {
            return Vec::new();
        }
        let Some(readiness) = self
            .remote_status
            .as_deref()
            .map(RemoteStatus::pair_readiness)
        else {
            return vec![Request::RemoteStatus];
        };
        match readiness {
            PairReadiness::Ready => {
                self.remote_pair = PairWait::Idle;
                vec![Request::RemoteStartPairing]
            }
            PairReadiness::Off if self.remote_pair == PairWait::Asked => {
                match pled_harness_config::update_config_value(
                    &self.paths,
                    "remote.enabled",
                    pled_harness_config::toml::Value::Boolean(true),
                ) {
                    Ok(()) => {
                        self.remote_pair = PairWait::TurnedOn;
                        self.push_notice(t!("app-remote-turned-on"));
                    }
                    Err(failure) => {
                        self.remote_pair = PairWait::Idle;
                        self.push_notice_with_level(
                            ToastLevel::Error,
                            t!("app-remote-enable-failed", error = failure.to_string()),
                        );
                    }
                }
                Vec::new()
            }
            PairReadiness::Off | PairReadiness::Connecting => Vec::new(),
            PairReadiness::Unreachable => {
                self.remote_pair = PairWait::Idle;
                let detail = self
                    .remote_status
                    .as_deref()
                    .and_then(|status| status.detail.as_deref());
                let msg = match detail {
                    Some(detail) => t!("app-remote-relay-unreachable-detail", detail = detail),
                    None => t!("app-remote-relay-unreachable"),
                };
                self.push_notice_with_level(ToastLevel::Warn, msg);
                Vec::new()
            }
        }
    }

    /// A status (reply or event) arrived. An offer the daemon no longer holds — spent,
    /// cancelled, expired — takes its QR code with it.
    pub fn apply_remote_status(&mut self, status: Box<RemoteStatus>) {
        if status.pairing_expires_at.is_none() {
            self.remote_pairing = None;
        }
        self.remote_status = Some(status);
        self.dirty = true;
    }

    /// A pairing offer arrived; after `/remote` it also goes into the transcript.
    pub fn apply_remote_pairing(&mut self, offer: Box<RemotePairing>) {
        if std::mem::take(&mut self.remote_announce) {
            self.push_notice(pairing_notice(&offer));
        }
        self.remote_pairing = Some(offer);
        self.dirty = true;
    }
}

/// What `/remote` prints: the QR code (when the code fits one) and the text to paste.
pub fn pairing_notice(offer: &RemotePairing) -> String {
    let mut text = t!("app-remote-pairing-header");
    text.push('\n');
    if let Some(qr) = QrMatrix::encode(&offer.code) {
        for line in qr.half_block_lines() {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text.push_str(&t!("app-remote-pairing-code-prompt"));
    text.push('\n');
    text.push_str(&offer.code);
    text
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
