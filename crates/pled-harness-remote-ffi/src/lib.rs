//! UniFFI bridge exposing `RcEngine`, `KeyVault`, and `RcEventListener` to Kotlin and Swift.

uniffi::setup_scaffolding!();

mod convert;
mod engine;
mod helpers;
mod hosts;
mod types;

pub use engine::RcEngine;
pub use types::{
    KeyVault, RcAttachment, RcAuthInfo, RcConnectionState, RcError, RcEventListener, RcHostInfo,
    RcModelInfo, RcPermissionDecision, RcPermissionRequest, RcQuestionAnswer, RcQuestionOption,
    RcQuestionRequest, RcSessionMeta, RcSnapshot, RcTaskInfo, RcTranscriptItem, RcUploadedFile,
};

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod ffi_tests;
