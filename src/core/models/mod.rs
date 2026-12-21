//! Models: the domain types and row decoders, grouped by feature domain.
//! Shared types (auth, config, filesystem, model verification, settings,
//! usage, user settings) stay flat at the root.

pub mod auth;
pub mod chat;
pub mod config;
pub mod filesystem;
pub mod memory;
pub mod model_verification;
pub mod providers;
pub mod settings;
pub mod usage;
pub mod user_settings;
