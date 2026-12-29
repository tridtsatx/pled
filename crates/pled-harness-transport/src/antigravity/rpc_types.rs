//! Shared error, turn-tracking, and bounded stderr-tail types for [`super::rpc::RpcProcess`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::Value;
use tokio::sync::oneshot;

use crate::TransportError;
use crate::antigravity::inbox::TurnInbox;
use crate::antigravity::protocol::{
    ACP_ERR_AUTH_REQUIRED, ACP_ERR_REQUEST_CANCELLED, ACP_ERR_SESSION_NOT_FOUND,
    JSONRPC_METHOD_NOT_FOUND,
};

const MAX_STDERR_TAIL_BYTES: usize = 2048;

/// Error returned by a JSON-RPC call.
#[derive(Clone, Debug)]
pub(crate) enum RpcError {
    Remote {
        code: i64,
        message: String,
    },
    Exited {
        command: String,
        status: String,
        stderr_tail: String,
    },
    Protocol(String),
}

impl RpcError {
    pub(crate) fn into_transport_error(self, login_hint: &str) -> TransportError {
        match self {
            RpcError::Remote { code, message } => {
                let lower = message.to_ascii_lowercase();
                if code == ACP_ERR_AUTH_REQUIRED
                    || lower.contains("authentication required")
                    || lower.contains("unauthenticated")
                    || lower.contains("not signed in")
                {
                    TransportError::NotSignedIn(format!(
                        "{message} (run `{login_hint}` to sign in)"
                    ))
                } else if code == ACP_ERR_SESSION_NOT_FOUND
                    || lower.contains("session not found")
                    || lower.contains("trajectory not found")
                {
                    TransportError::SessionNotFound(message)
                } else if code == JSONRPC_METHOD_NOT_FOUND {
                    TransportError::Unsupported("method not found")
                } else if code == ACP_ERR_REQUEST_CANCELLED {
                    TransportError::Cancelled
                } else {
                    TransportError::Remote(message)
                }
            }
            RpcError::Exited {
                command,
                status,
                stderr_tail,
            } => TransportError::Exited {
                command,
                status,
                stderr_tail,
            },
            RpcError::Protocol(msg) => TransportError::Protocol(msg),
        }
    }

    pub(crate) fn is_method_not_found(&self) -> bool {
        matches!(
            self,
            RpcError::Remote {
                code: JSONRPC_METHOD_NOT_FOUND,
                ..
            }
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ExitInfo {
    pub(crate) status: String,
    pub(crate) stderr_tail: String,
}

pub(crate) struct ActiveTurnEntry {
    pub(crate) prompt_id: u64,
    pub(crate) pending_ids: HashSet<u64>,
    pub(crate) last_result: Option<Result<Value, RpcError>>,
    pub(crate) inbox: Arc<TurnInbox>,
}

#[derive(Default)]
pub(crate) struct ActiveTurns {
    pub(crate) by_session: HashMap<String, ActiveTurnEntry>,
    pub(crate) prompt_ids: HashMap<u64, String>,
}

pub(crate) type PendingSender = oneshot::Sender<Result<Value, RpcError>>;
pub(crate) type PendingMap = Arc<StdMutex<HashMap<u64, PendingSender>>>;

pub(crate) struct SessionPermissions {
    pub(crate) mcp_tools: Vec<String>,
    pub(crate) native_web_search: bool,
}

/// Bounded tail buffer (≤ 2 KB) for child stderr output.
#[derive(Default)]
pub(crate) struct StderrTail {
    bytes: VecDeque<u8>,
}

impl StderrTail {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        if chunk.len() >= MAX_STDERR_TAIL_BYTES {
            self.bytes.clear();
            let start = chunk.len() - MAX_STDERR_TAIL_BYTES;
            self.bytes.extend(&chunk[start..]);
            return;
        }
        let overflow = (self.bytes.len() + chunk.len()).saturating_sub(MAX_STDERR_TAIL_BYTES);
        for _ in 0..overflow {
            self.bytes.pop_front();
        }
        self.bytes.extend(chunk);
    }

    pub(crate) fn as_lossy_string(&self) -> String {
        let slice: Vec<u8> = self.bytes.iter().copied().collect();
        String::from_utf8_lossy(&slice).trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_session_not_found_unsupported_and_not_signed_in() {
        let nf = RpcError::Remote {
            code: ACP_ERR_SESSION_NOT_FOUND,
            message: "gone".to_string(),
        }
        .into_transport_error("agy login");
        assert!(matches!(nf, TransportError::SessionNotFound(m) if m == "gone"));

        let unsup = RpcError::Remote {
            code: JSONRPC_METHOD_NOT_FOUND,
            message: "nope".to_string(),
        }
        .into_transport_error("agy login");
        assert!(matches!(unsup, TransportError::Unsupported(_)));

        let auth = RpcError::Remote {
            code: ACP_ERR_AUTH_REQUIRED,
            message: "login required".to_string(),
        }
        .into_transport_error("agy login");
        assert!(matches!(auth, TransportError::NotSignedIn(m) if m.contains("agy login")));
    }
}
