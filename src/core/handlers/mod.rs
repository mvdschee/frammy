//! Handlers: the domain logic, grouped by feature domain. Shared
//! infrastructure (auth, usage), the filesystem layer (with its confined
//! submodule) and the background scheduler (tasks) stay at the root.

pub mod artifact;
pub mod auth;
pub mod chat;
pub mod filesystem;
pub mod memory;
pub mod project;
pub mod providers;
pub mod purge;
pub mod settings;
pub mod storage;
pub mod tasks;
pub mod usage;

#[cfg(test)]
#[path = "guards.test.rs"]
mod guards_test;
#[cfg(test)]
#[path = "ownership.test.rs"]
mod ownership_test;
