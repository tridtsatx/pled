//! UI-agnostic client state shared by Pled Harness frontends.
//!
//! Holds everything a frontend needs besides drawing: daemon event reducers, the transcript
//! model, permission/question state, slash commands, caches, file completion and daemon
//! orchestration. No ratatui, crossterm or gpui types
//! (spec: docs/superpowers/specs/2026-12-07-pled-gui-design.md §5).

pub mod action;
pub mod app;
pub mod at_complete;
pub mod bash;
pub mod cache;
pub mod commands;
pub mod error_text;
pub mod file_index;
pub mod language;
pub mod lock;
pub mod model_catalog;
pub mod qr;
pub mod sandbox_view;
pub mod settings_catalog;
pub mod state;
pub mod timing;
