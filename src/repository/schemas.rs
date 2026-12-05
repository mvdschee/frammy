// Every SQL query as a pub const, grouped by table. No SQL anywhere else.
// `*`-selects name the columns explicitly so TryFrom<&Row> can't break silently
// when a migration adds one.

// --- USERS ---
pub const USERS_FIND_BY_EMAIL: &str =
	"SELECT id, email, name, password_hash, role, created_at FROM users WHERE email = ?1";
pub const USERS_FIND_BY_ID: &str =
	"SELECT id, email, name, password_hash, role, created_at FROM users WHERE id = ?1";
pub const USERS_INSERT: &str = "INSERT INTO users (id, email, name, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
pub const USERS_UPDATE_PASSWORD: &str = "UPDATE users SET password_hash = ?1 WHERE id = ?2";
pub const USERS_COUNT: &str = "SELECT count(*) FROM users";
pub const USERS_DELETE: &str = "DELETE FROM users WHERE id = ?1";

// --- WHITELIST ---
pub const WHITELIST_ADD: &str =
	"INSERT INTO whitelist (email) VALUES (?1) ON CONFLICT (email) DO NOTHING";
pub const WHITELIST_REMOVE: &str = "DELETE FROM whitelist WHERE email = ?1";
pub const WHITELIST_LIST: &str = "SELECT email FROM whitelist";
pub const WHITELIST_CONTAINS: &str = "SELECT count(*) FROM whitelist WHERE email = ?1";

// --- REFRESH TOKENS ---
pub const REFRESH_TOKENS_INSERT: &str = "INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5)";
pub const REFRESH_TOKENS_FIND_BY_HASH: &str = "SELECT id, user_id, token_hash, expires_at, created_at FROM refresh_tokens WHERE token_hash = ?1";
/// Consumes a token: one call returns it and removes it, so it can't be used twice.
pub const REFRESH_TOKENS_TAKE_BY_HASH: &str = "DELETE FROM refresh_tokens WHERE token_hash = ?1 RETURNING id, user_id, token_hash, expires_at, created_at";
pub const REFRESH_TOKENS_DELETE: &str = "DELETE FROM refresh_tokens WHERE token_hash = ?1";
pub const REFRESH_TOKENS_DELETE_BY_USER: &str = "DELETE FROM refresh_tokens WHERE user_id = ?1";

// --- CONVERSATIONS ---
pub const CONVERSATIONS_INSERT: &str = "INSERT INTO conversations (id, user_id, title, provider, model, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub const CONVERSATIONS_FIND_BY_ID: &str = "SELECT id, user_id, title, provider, model, created_at, updated_at FROM conversations WHERE id = ?1";
pub const CONVERSATIONS_LIST_BY_USER: &str = "SELECT id, user_id, title, provider, model, created_at, updated_at FROM conversations WHERE user_id = ?1 ORDER BY updated_at DESC";
pub const CONVERSATIONS_UPDATE_SETTINGS: &str =
	"UPDATE conversations SET title = ?2, provider = ?3, model = ?4, updated_at = ?5 WHERE id = ?1";
pub const CONVERSATIONS_TOUCH: &str = "UPDATE conversations SET updated_at = ?2 WHERE id = ?1";
pub const CONVERSATIONS_DELETE: &str = "DELETE FROM conversations WHERE id = ?1";

// --- MESSAGES ---
pub const MESSAGES_INSERT: &str = "INSERT INTO messages (id, conversation_id, role, content, tool_call_id, tool_calls_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub const MESSAGES_LIST_BY_CONVERSATION: &str = "SELECT id, conversation_id, role, content, tool_call_id, tool_calls_json, created_at FROM messages WHERE conversation_id = ?1 ORDER BY created_at, rowid";
pub const MESSAGES_DELETE_BY_CONVERSATION: &str = "DELETE FROM messages WHERE conversation_id = ?1";

// --- PROVIDER KEYS ---
// The api_key column is never selected by an API path.
pub const PROVIDER_KEYS_UPSERT: &str = "INSERT INTO provider_keys (user_id, provider, api_key, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id, provider) DO UPDATE SET api_key = excluded.api_key, updated_at = excluded.updated_at";
pub const PROVIDER_KEYS_FIND: &str = "SELECT user_id, provider, api_key, updated_at FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_DELETE: &str =
	"DELETE FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_LIST_PROVIDERS: &str =
	"SELECT provider FROM provider_keys WHERE user_id = ?1";
