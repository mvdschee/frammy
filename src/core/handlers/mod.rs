//! Handlers: the domain logic, grouped by feature domain. Shared
//! infrastructure (auth, filesystem, usage) and the background scheduler
//! (tasks) stay flat at the root.

pub mod artifact;
pub mod auth;
pub mod chat;
pub mod filesystem;
pub mod memory;
pub mod project;
pub mod providers;
pub mod purge;
pub mod settings;
pub mod tasks;
pub mod usage;
