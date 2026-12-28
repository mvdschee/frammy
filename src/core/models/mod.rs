//! Models: the domain types and row decoders, grouped by feature domain.
//! Shared types (auth, config, filesystem, model verification, settings,
//! usage, user settings) stay flat at the root.

pub mod artifact;
pub mod auth;
pub mod chat;
pub mod config;
pub mod filesystem;
pub mod lifecycle;
pub mod memory;
pub mod model_verification;
pub mod project;
pub mod providers;
pub mod settings;
pub mod tasks;
pub mod usage;
pub mod user_settings;

/// Longest title we store or display: shared by conversations and artifacts
/// so every title is bounded the same way.
pub const TITLE_MAX_CHARS: usize = 60;
