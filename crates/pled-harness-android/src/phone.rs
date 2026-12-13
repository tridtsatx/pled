//! Only platform operations cross JNI. Notifications never receive daemon text or identifiers.

use pled_harness_remote_client::IdentityCipher;
use tokio::sync::oneshot;

use crate::pairing::PairIssue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Permission,
    Question,
}

pub trait Phone: IdentityCipher + Send + Sync {
    fn scan(&self) -> oneshot::Receiver<Option<String>>;
    fn scan_label(&self) -> String;
    fn pairing_error(&self, issue: PairIssue) -> String;
    fn clear_key(&self) -> Result<(), String>;
    fn monitor(&self, enabled: bool);
    fn monitoring(&self) -> bool;
    fn alert(&self, prompt: Prompt);
}
