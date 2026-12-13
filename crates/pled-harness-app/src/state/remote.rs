//! A pairing offer belongs to the current remote-control session.

use pled_harness_types::{RemotePairing, RemoteStatus};

use super::{ClientState, TranscriptRender};

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;

impl<T: TranscriptRender, D> ClientState<T, D> {
    pub fn apply_remote_status(&mut self, status: Box<RemoteStatus>) {
        if status.pairing_expires_at.is_none() {
            self.remote_pairing = None;
        }
        self.remote_status = Some(status);
    }

    pub fn apply_remote_pairing(&mut self, offer: Box<RemotePairing>) {
        self.remote_pairing = Some(offer);
    }
}
