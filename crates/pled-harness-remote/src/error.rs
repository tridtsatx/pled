//! The crate's error type.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("noise: {0}")]
    Noise(#[from] snow::Error),
    #[error("{what}: {source}")]
    Io {
        what: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {reason}")]
    Store { path: PathBuf, reason: String },
    #[error("invalid pairing code: {0}")]
    PairingCode(&'static str),
    #[error("pairing refused: {0}")]
    PairingRefused(String),
    #[error("the host refused the session: {0}")]
    Refused(String),
    #[error("relay: {0}")]
    Relay(String),
    #[error("protocol violation: {0}")]
    Protocol(&'static str),
    #[error("{0}")]
    Invalid(String),
    #[error("timed out: {0}")]
    Timeout(&'static str),
    #[error("the session ended: {0}")]
    Closed(String),
}

impl RemoteError {
    pub(crate) fn io(what: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            what: what.into(),
            source,
        }
    }
}

impl From<pled_harness_remote_proto::ProtoError> for RemoteError {
    fn from(error: pled_harness_remote_proto::ProtoError) -> Self {
        match error {
            pled_harness_remote_proto::ProtoError::Noise(err) => Self::Noise(err),
            pled_harness_remote_proto::ProtoError::PairingCode(msg) => Self::PairingCode(msg),
            pled_harness_remote_proto::ProtoError::Protocol(msg) => Self::Protocol(msg),
            pled_harness_remote_proto::ProtoError::Invalid(msg) => Self::Invalid(msg),
        }
    }
}
