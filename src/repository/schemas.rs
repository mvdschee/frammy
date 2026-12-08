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
pub const USERS_UPDATE_NAME: &str = "UPDATE users SET name = ?1 WHERE id = ?2";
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
pub const CONVERSATIONS_INSERT: &str = "INSERT INTO conversations (id, user_id, title, provider, model, effort, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
pub const CONVERSATIONS_FIND_BY_ID: &str = "SELECT id, user_id, title, provider, model, effort, created_at, updated_at FROM conversations WHERE id = ?1";
pub const CONVERSATIONS_LIST_BY_USER: &str = "SELECT id, user_id, title, provider, model, effort, created_at, updated_at FROM conversations WHERE user_id = ?1 ORDER BY updated_at DESC";
pub const CONVERSATIONS_UPDATE_SETTINGS: &str = "UPDATE conversations SET title = ?2, provider = ?3, model = ?4, effort = ?5, updated_at = ?6 WHERE id = ?1";
pub const CONVERSATIONS_UPDATE_TITLE: &str = "UPDATE conversations SET title = ?2 WHERE id = ?1";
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

// --- PROVIDER CONFIG ---
// Instance-wide provider configuration (admin-writable): which providers are
// enabled, the zero-retention preference, the allowed models per provider and
// the per-provider compacting model.
pub const PROVIDER_CONFIG_UPSERT: &str = "INSERT INTO provider_config (provider, enabled, zero_retention, compaction_model, updated_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (provider) DO UPDATE SET enabled = excluded.enabled, zero_retention = excluded.zero_retention, compaction_model = excluded.compaction_model, updated_at = excluded.updated_at";
pub const PROVIDER_CONFIG_LIST: &str =
	"SELECT provider, enabled, zero_retention, compaction_model, updated_at FROM provider_config";
pub const ALLOWED_MODELS_INSERT: &str =
	"INSERT INTO instance_allowed_models (provider, model) VALUES (?1, ?2)";
pub const ALLOWED_MODELS_LIST: &str = "SELECT provider, model FROM instance_allowed_models";
pub const ALLOWED_MODELS_DELETE_FOR_PROVIDER: &str =
	"DELETE FROM instance_allowed_models WHERE provider = ?1";

// --- MODEL VERIFICATIONS ---
// Result of the admin's per-model verification request.
pub const MODEL_VERIFICATIONS_UPSERT: &str = "INSERT INTO model_verifications (user_id, provider, model, status, detail, verified_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (user_id, provider, model) DO UPDATE SET status = excluded.status, detail = excluded.detail, verified_at = excluded.verified_at";
pub const MODEL_VERIFICATIONS_LIST_BY_PROVIDER: &str = "SELECT provider, model, status, detail, verified_at FROM model_verifications WHERE user_id = ?1 AND provider = ?2";

// --- INSTANCE KV ---
// Scalar instance-wide choices as key/value rows (the settings JSON blob).
pub const INSTANCE_KV_UPSERT: &str = "INSERT INTO instance_kv (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
pub const INSTANCE_KV_DELETE: &str = "DELETE FROM instance_kv WHERE key = ?1";
pub const INSTANCE_KV_LIST: &str = "SELECT key, value FROM instance_kv";

// --- USER KV ---
// Scalar per-user choices as key/value rows (the settings JSON blob).
pub const USER_KV_UPSERT: &str = "INSERT INTO user_kv (user_id, key, value) VALUES (?1, ?2, ?3) ON CONFLICT (user_id, key) DO UPDATE SET value = excluded.value";
pub const USER_KV_FIND: &str =
	"SELECT user_id, key, value FROM user_kv WHERE user_id = ?1 AND key = ?2";
pub const USER_KV_DELETE: &str = "DELETE FROM user_kv WHERE user_id = ?1 AND key = ?2";
