//! Chat domain: conversations, streamed replies, attachments, and the
//! background pipeline (compaction, titles, tool execution, model verification).

pub mod attachments;
pub mod chat_tools;
pub mod compaction;
pub mod conversations;
pub mod cross_chat;
pub mod diff;
pub mod groups;
pub mod model_verification;
pub mod stream_hub;
pub mod virtual_fs;
