//! Handlers: the domain logic for each feature (chat, auth, providers,
//! settings, memories, etc.).

pub mod attachments;
pub mod auth;
pub mod chat;
pub mod chat_tools;
pub mod compaction;
pub mod diff;
pub mod filesystem;
pub mod instance_settings;
pub mod instruction;
pub mod memories;
pub mod memory_extract;
pub mod model_verification;
pub mod providers;
pub mod stream_hub;
pub mod tasks;
pub mod usage;
pub mod user_settings;
