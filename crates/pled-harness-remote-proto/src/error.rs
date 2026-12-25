//! Error type for the sans-IO remote-control protocol core.

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("noise: {0}")]
    Noise(#[from] snow::Error),
    #[error("invalid pairing code: {0}")]
    PairingCode(&'static str),
    #[error("protocol violation: {0}")]
    Protocol(&'static str),
    #[error("{0}")]
    Invalid(String),
}
