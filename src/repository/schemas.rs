//! Schemas: the SQL query constants, grouped by table.

// Every SQL query as a pub const, grouped by table. No SQL anywhere else.
// `*`-selects name the columns explicitly so TryFrom<&Row> can't break silently
// when a migration adds one.

// --- USERS ---
pub const USERS_FIND_BY_EMAIL: &str =
	"SELECT id, email, name, password_hash, role, created_at FROM users WHERE email = ?1";
pub const USERS_FIND_BY_ID: &str =
	"SELECT id, email, name, password_hash, role, created_at FROM users WHERE id = ?1";
pub const USERS_INSERT: &str = "INSERT INTO users (id, email, name, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
/// Inserts only while the table is empty, so concurrent first logins cannot
/// create two admins. Affects 0 rows when an account already exists.
pub const USERS_INSERT_FIRST_ADMIN: &str = "INSERT INTO users (id, email, name, password_hash, role, created_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE NOT EXISTS (SELECT 1 FROM users)";
pub const USERS_UPDATE_PASSWORD: &str = "UPDATE users SET password_hash = ?1 WHERE id = ?2";
pub const USERS_UPDATE_NAME: &str = "UPDATE users SET name = ?1 WHERE id = ?2";
pub const USERS_COUNT: &str = "SELECT count(*) FROM users";
pub const USERS_DELETE: &str = "DELETE FROM users WHERE id = ?1";
/// Bare id list for background jobs that iterate every account.
pub const USERS_LIST_IDS: &str = "SELECT id FROM users";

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
/// Counts one "return": a send arriving after the idle threshold (see
/// `compaction::note_return`).
pub const CONVERSATIONS_RETURNS_INC: &str =
	"UPDATE conversations SET returns = returns + 1 WHERE id = ?1";
/// Background compaction candidates: stale (updated_at before ?1), last
/// message is an assistant turn (nobody is mid-turn), the user has come
/// back to it at least ?3 times (returns), oldest first, bounded by ?2.
pub const CONVERSATIONS_LIST_COMPACTION_CANDIDATES: &str = "SELECT id, user_id, title, provider, model, effort, created_at, updated_at FROM conversations WHERE updated_at < ?1 AND (SELECT role FROM messages WHERE conversation_id = conversations.id ORDER BY rowid DESC LIMIT 1) = 'assistant' AND returns >= ?3 ORDER BY updated_at LIMIT ?2";

// --- MESSAGES ---
pub const MESSAGES_INSERT: &str = "INSERT INTO messages (id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";
pub const MESSAGES_LIST_BY_CONVERSATION: &str = "SELECT id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM messages WHERE conversation_id = ?1 ORDER BY created_at, rowid";
pub const MESSAGES_DELETE_BY_CONVERSATION: &str = "DELETE FROM messages WHERE conversation_id = ?1";

// --- CONVERSATION COMPACTIONS ---
pub const COMPACTIONS_INSERT: &str = "INSERT INTO conversation_compactions (id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
pub const COMPACTIONS_LATEST_BY_CONVERSATION: &str = "SELECT id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at FROM conversation_compactions WHERE conversation_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1";
/// The account's most recent compaction runs, newest first, with the
/// conversation's title for the settings status list. Bounded by ?2.
pub const COMPACTIONS_RECENT_FOR_USER: &str = "SELECT k.id, k.conversation_id, c.title AS conversation_title, k.tokens_before, k.tokens_after, k.model, k.created_at FROM conversation_compactions k JOIN conversations c ON c.id = k.conversation_id WHERE c.user_id = ?1 ORDER BY k.created_at DESC, k.rowid DESC LIMIT ?2";

// --- USAGE ---
/// Per month × provider totals over the caller's usage: assistant rows on
/// `messages` UNION ALL the background-task ledger, which carries its own
/// provider. Providers without tokens (future image generations) sum to
/// NULL, which reads as "not reported" instead of a silent zero.
pub const USAGE_MONTHLY_BY_PROVIDER: &str = "SELECT month, provider, SUM(prompt_tokens) AS prompt_tokens, SUM(completion_tokens) AS completion_tokens, SUM(cached_tokens) AS cached_tokens, SUM(cost_usd) AS cost_usd FROM (SELECT strftime('%Y-%m', m.created_at) AS month, c.provider AS provider, m.prompt_tokens AS prompt_tokens, m.completion_tokens AS completion_tokens, m.cached_tokens AS cached_tokens, m.cost_usd AS cost_usd FROM messages m JOIN conversations c ON c.id = m.conversation_id WHERE c.user_id = ?1 AND m.role = 'assistant' AND (m.prompt_tokens IS NOT NULL OR m.completion_tokens IS NOT NULL OR m.cached_tokens IS NOT NULL OR m.cost_usd IS NOT NULL) AND m.created_at >= ?2 UNION ALL SELECT strftime('%Y-%m', created_at) AS month, provider, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM usage_events WHERE user_id = ?1 AND created_at >= ?2) GROUP BY month, provider ORDER BY month DESC, provider";

// --- USAGE EVENTS ---
// Token and cost rows for background-task model calls (no message row). The
// report unions these with the messages table: labeled `chat` in the task
// grouping, and under the ledger row's own provider in the provider totals.
pub const USAGE_EVENTS_INSERT: &str = "INSERT INTO usage_events (id, user_id, provider, model, task_type, prompt_tokens, completion_tokens, cached_tokens, cost_usd, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)";
/// Per month × task-type totals over the caller's usage: assistant rows on
/// `messages` labeled `chat`, plus the background-task ledger. Providers
/// without tokens sum to NULL, which reads as "not reported" instead of a
/// silent zero.
pub const USAGE_MONTHLY_BY_TASK: &str = "SELECT month, task_type, SUM(prompt_tokens) AS prompt_tokens, SUM(completion_tokens) AS completion_tokens, SUM(cached_tokens) AS cached_tokens, SUM(cost_usd) AS cost_usd FROM (SELECT strftime('%Y-%m', m.created_at) AS month, 'chat' AS task_type, m.prompt_tokens AS prompt_tokens, m.completion_tokens AS completion_tokens, m.cached_tokens AS cached_tokens, m.cost_usd AS cost_usd FROM messages m JOIN conversations c ON c.id = m.conversation_id WHERE c.user_id = ?1 AND m.role = 'assistant' AND (m.prompt_tokens IS NOT NULL OR m.completion_tokens IS NOT NULL OR m.cached_tokens IS NOT NULL OR m.cost_usd IS NOT NULL) UNION ALL SELECT strftime('%Y-%m', created_at) AS month, task_type, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM usage_events WHERE user_id = ?1) WHERE month >= ?2 GROUP BY month, task_type ORDER BY month DESC, task_type";

// --- MEMORY EXTRACTION ---
// The per-conversation cursor and run bookkeeping for the background memory
// extraction job. Messages load from the cursor's created_at inclusive; the
// runner skips up to and including the cursor message id, so two messages
// with the same created_at cannot skip one or replay one.
pub const MESSAGES_LIST_FROM: &str = "SELECT id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM messages WHERE conversation_id = ?1 AND created_at >= ?2 ORDER BY created_at, rowid";
pub const MEMORY_PROGRESS_GET: &str = "SELECT conversation_id, user_id, last_message_id, last_message_created_at, updated_at FROM memory_progress WHERE conversation_id = ?1";
pub const MEMORY_PROGRESS_LIST_BY_USER: &str = "SELECT conversation_id, user_id, last_message_id, last_message_created_at, updated_at FROM memory_progress WHERE user_id = ?1";
pub const MEMORY_PROGRESS_UPSERT: &str = "INSERT INTO memory_progress (conversation_id, user_id, last_message_id, last_message_created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (conversation_id) DO UPDATE SET user_id = excluded.user_id, last_message_id = excluded.last_message_id, last_message_created_at = excluded.last_message_created_at, updated_at = excluded.updated_at";
/// Cursor rows whose conversation was deleted (no foreign_keys pragma, so no
/// cascade fires).
pub const MEMORY_PROGRESS_DELETE_MISSING: &str = "DELETE FROM memory_progress WHERE user_id = ?1 AND conversation_id NOT IN (SELECT id FROM conversations)";
pub const MEMORY_RUNS_GET: &str = "SELECT user_id, last_success_at, last_attempt_at, last_error FROM memory_runs WHERE user_id = ?1";
pub const MEMORY_RUNS_UPSERT: &str = "INSERT INTO memory_runs (user_id, last_success_at, last_attempt_at, last_error) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id) DO UPDATE SET last_success_at = excluded.last_success_at, last_attempt_at = excluded.last_attempt_at, last_error = excluded.last_error";
/// Admin status list: every account with its run bookkeeping (nulls when the
/// account never ran). LEFT JOIN so accounts without a run still show up.
pub const MEMORY_RUNS_LIST: &str = "SELECT u.id, u.email, r.last_success_at, r.last_attempt_at, r.last_error FROM users u LEFT JOIN memory_runs r ON r.user_id = u.id ORDER BY u.email";
pub const MEMORY_COMPACTIONS_LIST_BY_USER: &str = "SELECT user_id, path, last_compacted_at, last_size, compact_count FROM memory_compactions WHERE user_id = ?1";
pub const MEMORY_COMPACTIONS_UPSERT: &str = "INSERT INTO memory_compactions (user_id, path, last_compacted_at, last_size, compact_count) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (user_id, path) DO UPDATE SET last_compacted_at = excluded.last_compacted_at, last_size = excluded.last_size, compact_count = excluded.compact_count";

// --- MODEL PRICING ---
pub const MODEL_PRICING_LIST: &str = "SELECT provider, model, prompt, completion, cache_read, cache_write, manual, updated_at FROM model_pricing ORDER BY provider, model";
pub const MODEL_PRICING_FIND: &str = "SELECT provider, model, prompt, completion, cache_read, cache_write, manual, updated_at FROM model_pricing WHERE provider = ?1 AND model = ?2";
pub const MODEL_PRICING_UPSERT_MANUAL: &str = "INSERT INTO model_pricing (provider, model, prompt, completion, cache_read, cache_write, manual, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7) ON CONFLICT (provider, model) DO UPDATE SET prompt = excluded.prompt, completion = excluded.completion, cache_read = excluded.cache_read, cache_write = excluded.cache_write, manual = 1, updated_at = excluded.updated_at";
/// Refreshes seeded rates only while the row is not a manual override.
pub const MODEL_PRICING_SEED: &str = "INSERT INTO model_pricing (provider, model, prompt, completion, cache_read, cache_write, manual, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7) ON CONFLICT (provider, model) DO UPDATE SET prompt = excluded.prompt, completion = excluded.completion, cache_read = excluded.cache_read, cache_write = excluded.cache_write, updated_at = excluded.updated_at WHERE model_pricing.manual = 0";
pub const MODEL_PRICING_DELETE: &str =
	"DELETE FROM model_pricing WHERE provider = ?1 AND model = ?2";

// --- MESSAGE ATTACHMENTS ---
pub const ATTACHMENTS_INSERT: &str = "INSERT INTO message_attachments (message_id, id, user_id, conversation_id, size, created_at, media_type) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub const ATTACHMENTS_LIST_BY_CONVERSATION: &str = "SELECT message_id, id, user_id, conversation_id, size, created_at, media_type FROM message_attachments WHERE conversation_id = ?1 ORDER BY rowid";
pub const ATTACHMENTS_FIND_BY_ID: &str = "SELECT message_id, id, user_id, conversation_id, size, created_at, media_type FROM message_attachments WHERE id = ?1";

// --- PROVIDER KEYS ---
// The api_key column is never selected by an API path.
pub const PROVIDER_KEYS_UPSERT: &str = "INSERT INTO provider_keys (user_id, provider, api_key, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id, provider) DO UPDATE SET api_key = excluded.api_key, updated_at = excluded.updated_at";
pub const PROVIDER_KEYS_FIND: &str = "SELECT user_id, provider, api_key, updated_at FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_DELETE: &str =
	"DELETE FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_LIST_PROVIDERS: &str =
	"SELECT provider FROM provider_keys WHERE user_id = ?1";

// --- MODEL VERIFICATIONS ---
// Result of the admin's per-model verification request.
pub const MODEL_VERIFICATIONS_UPSERT: &str = "INSERT INTO model_verifications (user_id, provider, model, status, detail, verified_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (user_id, provider, model) DO UPDATE SET status = excluded.status, detail = excluded.detail, verified_at = excluded.verified_at";
pub const MODEL_VERIFICATIONS_LIST_BY_PROVIDER: &str = "SELECT provider, model, status, detail, verified_at FROM model_verifications WHERE user_id = ?1 AND provider = ?2";

// --- INSTANCE KV ---
// Instance-wide choices as key/value rows (the settings JSON blob).
pub const INSTANCE_KV_UPSERT: &str = "INSERT INTO instance_kv (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
pub const INSTANCE_KV_DELETE: &str = "DELETE FROM instance_kv WHERE key = ?1";
pub const INSTANCE_KV_LIST: &str = "SELECT key, value FROM instance_kv";

// --- USER KV ---
// Scalar per-user choices as key/value rows (the settings JSON blob).
pub const USER_KV_UPSERT: &str = "INSERT INTO user_kv (user_id, key, value) VALUES (?1, ?2, ?3) ON CONFLICT (user_id, key) DO UPDATE SET value = excluded.value";
pub const USER_KV_FIND: &str =
	"SELECT user_id, key, value FROM user_kv WHERE user_id = ?1 AND key = ?2";
pub const USER_KV_DELETE: &str = "DELETE FROM user_kv WHERE user_id = ?1 AND key = ?2";
