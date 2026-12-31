//! Schemas: the SQL query constants, grouped by table.

// Every SQL query as a pub const, grouped by table. No SQL anywhere else.
// `*`-selects name the columns explicitly so TryFrom<&Row> can't break silently
// when a migration adds one.

// --- USERS ---
pub const USERS_FIND_BY_EMAIL: &str = "SELECT id, email, name, password_hash, role, session_version, created_at FROM users WHERE email = ?1";
pub const USERS_FIND_BY_ID: &str = "SELECT id, email, name, password_hash, role, session_version, created_at FROM users WHERE id = ?1";
pub const USERS_INSERT: &str = "INSERT INTO users (id, email, name, password_hash, role, session_version, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
/// Inserts only while the table is empty, so concurrent first logins cannot
/// create two admins. Affects 0 rows when an account already exists.
pub const USERS_INSERT_FIRST_ADMIN: &str = "INSERT INTO users (id, email, name, password_hash, role, session_version, created_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE NOT EXISTS (SELECT 1 FROM users)";
pub const USERS_UPDATE_PASSWORD: &str =
	"UPDATE users SET password_hash = ?1, session_version = session_version + 1 WHERE id = ?2";
pub const USERS_UPDATE_NAME: &str = "UPDATE users SET name = ?1 WHERE id = ?2";
pub const USERS_COUNT: &str = "SELECT count(*) FROM users";
pub const USERS_DELETE: &str = "DELETE FROM users WHERE id = ?1";
/// Every account for background jobs that iterate users: the id for work,
/// the email for redacted log attribution.
pub const USERS_LIST: &str = "SELECT id, email FROM users";
pub const USERS_FIND_EMAIL_BY_ID: &str = "SELECT email FROM users WHERE id = ?1";

// --- WHITELIST ---
/// Invite or reinvite: inserts the row or rotates its email-bound token hash
/// and expiry, invalidating any previous invite URL.
pub const WHITELIST_INVITE_UPSERT: &str = "INSERT INTO whitelist (email, token_hash, expires_at) VALUES (?1, ?2, ?3) ON CONFLICT (email) DO UPDATE SET token_hash = excluded.token_hash, expires_at = excluded.expires_at";
/// Stored invite hash and expiry (`NULL` for legacy rows that must be reinvited).
pub const WHITELIST_FIND_TOKEN_BY_EMAIL: &str =
	"SELECT token_hash, expires_at FROM whitelist WHERE email = ?1";
/// Consumes an invite only when both email and token hash match.
pub const WHITELIST_CONSUME: &str = "DELETE FROM whitelist WHERE email = ?1 AND token_hash = ?2";
pub const WHITELIST_REMOVE: &str = "DELETE FROM whitelist WHERE email = ?1";
pub const WHITELIST_LIST: &str = "SELECT email FROM whitelist";
pub const WHITELIST_PURGE_EXPIRED: &str =
	"DELETE FROM whitelist WHERE expires_at IS NOT NULL AND expires_at < ?1";

// --- REFRESH TOKENS ---
pub const REFRESH_TOKENS_INSERT: &str = "INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at, created_at, session_version, session_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub const REFRESH_TOKENS_FIND_BY_HASH: &str = "SELECT id, user_id, token_hash, expires_at, created_at, session_version, session_id, consumed_at FROM refresh_tokens WHERE token_hash = ?1";
/// Marks a live token rotated: the row stays until expiry so replay is detectable.
pub const REFRESH_TOKENS_MARK_CONSUMED: &str =
	"UPDATE refresh_tokens SET consumed_at = ?2 WHERE id = ?1 AND consumed_at IS NULL";
pub const REFRESH_TOKENS_DELETE: &str = "DELETE FROM refresh_tokens WHERE token_hash = ?1";
pub const REFRESH_TOKENS_DELETE_BY_USER: &str = "DELETE FROM refresh_tokens WHERE user_id = ?1";

// --- PASSWORD RESET TOKENS ---
/// One active reset token per account: issuing a new one replaces the old.
pub const PASSWORD_RESET_TOKENS_UPSERT: &str = "INSERT INTO password_reset_tokens (user_id, token_hash, session_version, expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash, session_version = excluded.session_version, expires_at = excluded.expires_at, created_at = excluded.created_at";
pub const PASSWORD_RESET_TOKENS_FIND_BY_HASH: &str = "SELECT user_id, token_hash, session_version, expires_at, created_at FROM password_reset_tokens WHERE token_hash = ?1";
pub const PASSWORD_RESET_TOKENS_DELETE_BY_USER: &str =
	"DELETE FROM password_reset_tokens WHERE user_id = ?1";
pub const PASSWORD_RESET_TOKENS_PURGE_EXPIRED: &str =
	"DELETE FROM password_reset_tokens WHERE expires_at < ?1";

// --- USER SESSIONS ---
/// The session allowlist: one row per login, keyed by the access token's
/// `sid` claim. Logout deletes the row and cascades its refresh tokens.
pub const SESSIONS_INSERT: &str = "INSERT INTO user_sessions (id, user_id, session_version, expires_at, absolute_expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
pub const SESSIONS_FIND_BY_ID: &str = "SELECT id, user_id, session_version, expires_at, absolute_expires_at, created_at FROM user_sessions WHERE id = ?1";
pub const SESSIONS_EXTEND: &str =
	"UPDATE user_sessions SET expires_at = ?2 WHERE id = ?1 AND user_id = ?3";
pub const SESSIONS_DELETE: &str = "DELETE FROM user_sessions WHERE id = ?1 AND user_id = ?2";
pub const SESSIONS_DELETE_BY_USER: &str = "DELETE FROM user_sessions WHERE user_id = ?1";
pub const SESSIONS_DELETE_BY_REFRESH_HASH: &str = "DELETE FROM user_sessions WHERE id IN (SELECT session_id FROM refresh_tokens WHERE token_hash = ?1)";

// --- CONVERSATIONS ---
pub const CONVERSATIONS_INSERT: &str = "INSERT INTO conversations (id, user_id, title, provider, model, effort, artifact_id, group_id, project_id, private, created_at, updated_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = ?2) AND (?7 IS NULL OR EXISTS (SELECT 1 FROM artifacts a WHERE a.id = ?7 AND a.user_id = ?2 AND a.deleted_at IS NULL)) AND (?8 IS NULL OR EXISTS (SELECT 1 FROM chat_groups g WHERE g.id = ?8 AND g.user_id = ?2)) AND (?9 IS NULL OR EXISTS (SELECT 1 FROM projects p WHERE p.id = ?9 AND p.user_id = ?2))";
pub const CONVERSATIONS_FIND_BY_ID: &str = "SELECT id, user_id, title, provider, model, effort, artifact_id, group_id, project_id, private, created_at, updated_at FROM conversations WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL";
pub const CONVERSATIONS_LIST_BY_USER: &str = "SELECT id, user_id, title, provider, model, effort, artifact_id, group_id, project_id, private, created_at, updated_at FROM conversations WHERE user_id = ?1 AND deleted_at IS NULL ORDER BY updated_at DESC";
pub const CONVERSATIONS_UPDATE_SETTINGS: &str = "UPDATE conversations SET title = ?2, provider = ?3, model = ?4, effort = ?5, artifact_id = ?6, group_id = ?7, project_id = ?8, private = ?9, updated_at = ?10 WHERE id = ?1 AND user_id = ?11 AND deleted_at IS NULL AND (?6 IS NULL OR EXISTS (SELECT 1 FROM artifacts a WHERE a.id = ?6 AND a.user_id = ?11 AND a.deleted_at IS NULL)) AND (?7 IS NULL OR EXISTS (SELECT 1 FROM chat_groups g WHERE g.id = ?7 AND g.user_id = ?11)) AND (?8 IS NULL OR EXISTS (SELECT 1 FROM projects p WHERE p.id = ?8 AND p.user_id = ?11))";
pub const CONVERSATIONS_UPDATE_TITLE: &str =
	"UPDATE conversations SET title = ?2 WHERE id = ?1 AND user_id = ?3 AND deleted_at IS NULL";
pub const CONVERSATIONS_TOUCH: &str = "UPDATE conversations SET updated_at = ?2 WHERE id = ?1 AND user_id = ?3 AND deleted_at IS NULL";
/// Soft delete: the row and its messages stay for the undo window; the
/// background purge removes them after the grace period. NULL-kept rows
/// only, so a double delete does not refresh the trash timestamp.
pub const CONVERSATIONS_SOFT_DELETE: &str = "UPDATE conversations SET deleted_at = ?2 WHERE id = ?1 AND user_id = ?3 AND deleted_at IS NULL";
/// Soft delete for a batch (the undo of bulk delete). The `?3…` id
/// placeholders are generated by [`conversations_bulk_sql`].
pub const CONVERSATIONS_BULK_SOFT_DELETE_PREFIX: &str = "UPDATE conversations SET deleted_at = ?2 WHERE user_id = ?1 AND deleted_at IS NULL AND id IN (";
/// Undo of the bulk soft delete. The `?2…` id placeholders are generated by
/// [`conversations_bulk_sql`]; ids the caller does not own are not matched,
/// and a restored count below the requested one reads as not found in the
/// web handler (no ghost re-insert on a stale undo). A conversation whose
/// purge job already claimed into `purging` is never restored.
pub const CONVERSATIONS_BULK_RESTORE_PREFIX: &str = "UPDATE conversations SET deleted_at = NULL WHERE user_id = ?1 AND deleted_at IS NOT NULL AND id IN (";
/// The placeholder index the bulk statements' id list starts at. The bulk
/// soft delete carries a timestamp at ?2 (so ids start at ?3); the restore
/// only carries the user id (ids start at ?2).
pub const BULK_SOFT_DELETE_FIRST_ID: usize = 3;
pub const BULK_RESTORE_FIRST_ID: usize = 2;
/// Builds the `IN (…)` suffix (closing paren included) for the bulk
/// soft-delete / restore statements: one placeholder per id, numbered from
/// the statement's `FIRST_ID`. SQL text generation stays here, where the
/// rest of the SQL lives.
pub fn conversations_bulk_sql(prefix: &str, first: usize, ids: usize) -> String {
	let placeholders = (0..ids).map(|i| format!("?{}", first + i)).collect::<Vec<_>>().join(", ");
	format!("{prefix}{placeholders})")
}

/// Restore suffix that refuses any conversation whose purge job has already
/// claimed into `purging`: once purging starts, a restore cannot resurrect it.
pub const CONVERSATIONS_RESTORE_REFUSE_PURGING: &str = " AND NOT EXISTS (SELECT 1 FROM purge_jobs p WHERE p.kind = 'conversation' AND p.target_id = conversations.id AND p.state = 'purging')";
/// The trash list for the settings' "recently deleted" section: every
/// soft-deleted conversation of the account, newest deletion first. The
/// restore undo keeps these rows alive until the background purge runs.
pub const CONVERSATIONS_LIST_TRASHED_BY_USER: &str = "SELECT id, user_id, title, artifact_id, updated_at, deleted_at FROM conversations WHERE user_id = ?1 AND deleted_at IS NOT NULL ORDER BY deleted_at DESC";
/// Counts one "return": a send arriving after the idle threshold (see
/// `compaction::note_return`).
pub const CONVERSATIONS_RETURNS_INC: &str = "UPDATE conversations SET returns = returns + 1 WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL";
/// Background compaction candidates: stale (updated_at before ?1), last
/// message is an assistant turn (nobody is mid-turn), the user has come
/// back to it at least ?3 times (returns), no compaction at or after the
/// last update (that state is already summarized), and not already checked
/// by the scheduler in this state (compaction_checked_at — otherwise a chat
/// with nothing to do is re-reported every tick and fills the batch limit),
/// oldest first, bounded by ?2.
pub const CONVERSATIONS_LIST_COMPACTION_CANDIDATES: &str = "SELECT id, user_id, title, provider, model, effort, artifact_id, group_id, project_id, private, created_at, updated_at FROM conversations WHERE deleted_at IS NULL AND updated_at < ?1 AND (SELECT role FROM messages WHERE conversation_id = conversations.id ORDER BY rowid DESC LIMIT 1) = 'assistant' AND returns >= ?3 AND (compaction_checked_at IS NULL OR compaction_checked_at < updated_at) AND NOT EXISTS (SELECT 1 FROM conversation_compactions k WHERE k.conversation_id = conversations.id AND k.created_at >= conversations.updated_at) ORDER BY updated_at LIMIT ?2";
/// Marks the state the scheduler evaluated as checked. The `updated_at = ?3`
/// guard keeps a message that arrived mid-check from being marked too: the
/// chat stays a candidate for the next tick.
pub const CONVERSATIONS_MARK_COMPACTION_CHECKED: &str = "UPDATE conversations SET compaction_checked_at = updated_at WHERE id = ?1 AND user_id = ?2 AND updated_at = ?3";
/// Cross-chat search (`chat_search`): the account's live conversations whose
/// title or last non-empty assistant response contains the query (LIKE
/// pattern with escaped wildcards at ?2). Chats linked to the current
/// artifact (?3, empty string when there is none) sort first, then chats in
/// the current project (?6) and group (?7), then newest activity; ?4 bounds
/// the results and ?5 (0/1) narrows to chats linked to ?3.
pub const CONVERSATIONS_SEARCH_BY_USER: &str = "SELECT s.id, s.title, s.artifact_id, s.project_id, s.group_id, s.updated_at, s.last_response FROM (SELECT c.id, c.title, c.artifact_id, c.project_id, c.group_id, c.updated_at, (SELECT m.content FROM messages m WHERE m.conversation_id = c.id AND m.role = 'assistant' AND TRIM(m.content) != '' ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) AS last_response FROM conversations c WHERE c.user_id = ?1 AND c.deleted_at IS NULL AND c.private = 0) s WHERE (COALESCE(s.title, '') LIKE ?2 ESCAPE '\\' OR COALESCE(s.last_response, '') LIKE ?2 ESCAPE '\\') AND (?5 = 0 OR s.artifact_id = ?3) ORDER BY (s.artifact_id IS NOT NULL AND s.artifact_id = ?3) DESC, (s.project_id IS NOT NULL AND s.project_id = ?6) DESC, (s.group_id IS NOT NULL AND s.group_id = ?7) DESC, s.updated_at DESC LIMIT ?4";

// --- CHAT GROUPS ---
pub const CHAT_GROUPS_INSERT: &str = "INSERT INTO chat_groups (id, user_id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)";
pub const CHAT_GROUPS_FIND_BY_ID: &str = "SELECT id, user_id, name, created_at, updated_at FROM chat_groups WHERE id = ?1 AND user_id = ?2";
/// The account's groups in creation order.
pub const CHAT_GROUPS_LIST_BY_USER: &str = "SELECT id, user_id, name, created_at, updated_at FROM chat_groups WHERE user_id = ?1 ORDER BY created_at, rowid";
pub const CHAT_GROUPS_UPDATE: &str =
	"UPDATE chat_groups SET name = ?2, updated_at = ?3 WHERE id = ?1 AND user_id = ?4";
pub const CHAT_GROUPS_DELETE: &str = "DELETE FROM chat_groups WHERE id = ?1 AND user_id = ?2";
/// Unlinks every conversation from a deleted group (they become unfiled).
pub const CONVERSATIONS_UNLINK_GROUP: &str =
	"UPDATE conversations SET group_id = NULL WHERE group_id = ?1 AND user_id = ?2";

// --- PROJECTS ---
pub const PROJECTS_INSERT: &str = "INSERT INTO projects (id, user_id, title, description, instruction, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub const PROJECTS_FIND_BY_ID: &str = "SELECT id, user_id, title, description, instruction, created_at, updated_at FROM projects WHERE id = ?1 AND user_id = ?2";
/// The account's projects, newest activity first.
pub const PROJECTS_LIST_BY_USER: &str = "SELECT id, user_id, title, description, instruction, created_at, updated_at FROM projects WHERE user_id = ?1 ORDER BY updated_at DESC, rowid DESC";
pub const PROJECTS_UPDATE: &str = "UPDATE projects SET title = ?2, description = ?3, instruction = ?4, updated_at = ?5 WHERE id = ?1 AND user_id = ?6";
pub const PROJECTS_DELETE: &str = "DELETE FROM projects WHERE id = ?1 AND user_id = ?2";
/// Unlinks every conversation from a deleted project (they become unfiled).
pub const CONVERSATIONS_UNLINK_PROJECT: &str =
	"UPDATE conversations SET project_id = NULL WHERE project_id = ?1 AND user_id = ?2";

// --- ARTIFACTS ---
pub const ARTIFACTS_INSERT: &str = "INSERT INTO artifacts (id, user_id, title, kind, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
pub const ARTIFACTS_FIND_BY_ID: &str = "SELECT id, user_id, title, kind, created_at, updated_at FROM artifacts WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL";
/// The account's live artifacts, newest activity first, each with the latest
/// linked non-deleted conversation id (NULL when no live chat points at it).
pub const ARTIFACTS_LIST_BY_USER: &str = "SELECT a.id, a.user_id, a.title, a.kind, a.created_at, a.updated_at, (SELECT c.id FROM conversations c WHERE c.artifact_id = a.id AND c.deleted_at IS NULL ORDER BY c.updated_at DESC, c.rowid DESC LIMIT 1) AS latest_conversation_id FROM artifacts a WHERE a.user_id = ?1 AND a.deleted_at IS NULL ORDER BY a.updated_at DESC";
/// Number of the artifact's other live linked chats created before this one
/// (rowid is insertion order).
pub const CONVERSATIONS_LINKED_OLDER_COUNT: &str = "SELECT COUNT(*) FROM conversations WHERE artifact_id = ?1 AND user_id = ?3 AND deleted_at IS NULL AND rowid < (SELECT rowid FROM conversations WHERE id = ?2 AND user_id = ?3)";
pub const ARTIFACTS_UPDATE_TITLE: &str = "UPDATE artifacts SET title = ?2, updated_at = ?3 WHERE id = ?1 AND user_id = ?4 AND deleted_at IS NULL";
/// Soft delete: the row stays for the undo window; the folder stays on disk.
pub const ARTIFACTS_SOFT_DELETE: &str =
	"UPDATE artifacts SET deleted_at = ?2 WHERE id = ?1 AND user_id = ?3 AND deleted_at IS NULL";
/// Restore one artifact from the trash (the delete undo): clears
/// `deleted_at`. An id the caller does not own, a live row, or one whose
/// purge job already claimed into `purging` is not matched; the web handler
/// reads a shortfall as not found (no ghost re-insert on a stale undo).
pub const ARTIFACTS_RESTORE_ONE: &str = "UPDATE artifacts SET deleted_at = NULL WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NOT NULL AND NOT EXISTS (SELECT 1 FROM purge_jobs p WHERE p.kind = 'artifact' AND p.target_id = artifacts.id AND p.state = 'purging')";
/// The trash list for the settings' "recently deleted" section: every
/// soft-deleted artifact of the account, newest deletion first. The restore
/// undo keeps these rows alive until the background purge runs.
pub const ARTIFACTS_LIST_TRASHED_BY_USER: &str = "SELECT id, title, updated_at, deleted_at FROM artifacts WHERE user_id = ?1 AND deleted_at IS NOT NULL ORDER BY deleted_at DESC";
/// Unlinks every conversation from a deleted artifact (any live or trashed
/// chat pointing at it).
pub const CONVERSATIONS_UNLINK_ARTIFACT: &str =
	"UPDATE conversations SET artifact_id = NULL WHERE artifact_id = ?1 AND user_id = ?2";

// --- ARTIFACT LINKS ---
/// Links two of the caller's live artifacts (any kind; no self-link): the
/// row exists only when both endpoints are owned and live, and an existing
/// link stays untouched (the PK makes a duplicate a no-op). The caller
/// pre-checks ownership, so zero affected rows read as "already linked".
pub const ARTIFACT_LINKS_ADD: &str = "INSERT INTO artifact_links (from_id, to_id, created_at) SELECT ?1, ?2, ?3 WHERE ?1 <> ?2 AND EXISTS (SELECT 1 FROM artifacts f WHERE f.id = ?1 AND f.user_id = ?4 AND f.deleted_at IS NULL) AND EXISTS (SELECT 1 FROM artifacts t WHERE t.id = ?2 AND t.user_id = ?4 AND t.deleted_at IS NULL) ON CONFLICT (from_id, to_id) DO NOTHING";
/// Removes one link of the caller's (the link table carries no owner, so the
/// guard reads it through the source artifact). Zero rows read as not found.
pub const ARTIFACT_LINKS_REMOVE: &str = "DELETE FROM artifact_links WHERE from_id = ?1 AND to_id = ?2 AND EXISTS (SELECT 1 FROM artifacts f WHERE f.id = ?1 AND f.user_id = ?3 AND f.deleted_at IS NULL)";
/// The live linked targets of one artifact, in link order. Soft-deleted
/// targets simply don't appear; hard-deleted ones cascade away.
pub const ARTIFACT_LINKS_LIST_FOR_SOURCE: &str = "SELECT t.id, t.title, t.kind FROM artifact_links l JOIN artifacts t ON t.id = l.to_id WHERE l.from_id = ?1 AND t.user_id = ?2 AND t.deleted_at IS NULL ORDER BY l.rowid";
/// The source's current link target, if any (the one-outgoing-link cap).
pub const ARTIFACT_LINKS_TARGET_FOR_SOURCE: &str =
	"SELECT to_id FROM artifact_links WHERE from_id = ?1 LIMIT 1";
/// Drops the source's links whose target sits in the trash: such a link
/// never injects and hides from the list, so it must not block a new one.
pub const ARTIFACT_LINKS_DELETE_DEAD_TARGETED: &str = "DELETE FROM artifact_links WHERE from_id = ?1 AND to_id IN (SELECT id FROM artifacts WHERE deleted_at IS NOT NULL)";

// --- MESSAGES ---
/// Ownership/live guard: the conversation must belong to `?13` and be live.
pub const MESSAGES_INSERT: &str = "INSERT INTO messages (id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 WHERE EXISTS (SELECT 1 FROM conversations WHERE id = ?2 AND user_id = ?13 AND deleted_at IS NULL)";
pub const MESSAGES_LIST_BY_CONVERSATION: &str = "SELECT m.id, m.conversation_id, m.role, m.content, m.reasoning, m.tool_call_id, m.tool_calls_json, m.created_at, m.prompt_tokens, m.completion_tokens, m.cached_tokens, m.cost_usd FROM messages m JOIN conversations c ON c.id = m.conversation_id WHERE m.conversation_id = ?1 AND c.user_id = ?2 ORDER BY m.created_at, m.rowid";

// --- CONVERSATION COMPACTIONS ---
/// Ownership/live guard: the conversation must belong to `?10` and be live.
pub const COMPACTIONS_INSERT: &str = "INSERT INTO conversation_compactions (id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 WHERE EXISTS (SELECT 1 FROM conversations WHERE id = ?2 AND user_id = ?10 AND deleted_at IS NULL)";
pub const COMPACTIONS_LATEST_BY_CONVERSATION: &str = "SELECT k.id, k.conversation_id, k.summary, k.key_moments, k.tokens_before, k.tokens_after, k.model, k.covered_through, k.created_at FROM conversation_compactions k JOIN conversations c ON c.id = k.conversation_id WHERE k.conversation_id = ?1 AND c.user_id = ?2 ORDER BY k.created_at DESC, k.rowid DESC LIMIT 1";
/// The account's most recent compaction runs, newest first, with the
/// conversation's title for the settings status list. Bounded by ?2.
pub const COMPACTIONS_RECENT_FOR_USER: &str = "SELECT k.id, k.conversation_id, c.title AS conversation_title, k.tokens_before, k.tokens_after, k.model, k.created_at FROM conversation_compactions k JOIN conversations c ON c.id = k.conversation_id WHERE c.user_id = ?1 AND c.deleted_at IS NULL ORDER BY k.created_at DESC, k.rowid DESC LIMIT ?2";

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
pub const MESSAGES_LIST_FROM: &str = "SELECT m.id, m.conversation_id, m.role, m.content, m.reasoning, m.tool_call_id, m.tool_calls_json, m.created_at, m.prompt_tokens, m.completion_tokens, m.cached_tokens, m.cost_usd FROM messages m JOIN conversations c ON c.id = m.conversation_id WHERE m.conversation_id = ?1 AND m.created_at >= ?2 AND c.user_id = ?3 ORDER BY m.created_at, m.rowid";
pub const MEMORY_PROGRESS_LIST_BY_USER: &str = "SELECT conversation_id, user_id, last_message_id, last_message_created_at, updated_at FROM memory_progress WHERE user_id = ?1";
pub const MEMORY_PROGRESS_UPSERT: &str = "INSERT INTO memory_progress (conversation_id, user_id, last_message_id, last_message_created_at, updated_at) SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM conversations WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL) ON CONFLICT (conversation_id) DO UPDATE SET last_message_id = excluded.last_message_id, last_message_created_at = excluded.last_message_created_at, updated_at = excluded.updated_at WHERE memory_progress.user_id = excluded.user_id";
/// Cursor rows whose conversation was deleted (foreign-key cascades already
/// remove them; kept as explicit cleanup for existing stores).
pub const MEMORY_PROGRESS_DELETE_MISSING: &str = "DELETE FROM memory_progress WHERE user_id = ?1 AND conversation_id NOT IN (SELECT id FROM conversations)";
pub const MEMORY_RUNS_GET: &str = "SELECT user_id, last_success_at, last_attempt_at, last_error FROM memory_runs WHERE user_id = ?1";
pub const MEMORY_RUNS_UPSERT: &str = "INSERT INTO memory_runs (user_id, last_success_at, last_attempt_at, last_error) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id) DO UPDATE SET last_success_at = excluded.last_success_at, last_attempt_at = excluded.last_attempt_at, last_error = excluded.last_error";
pub const MEMORY_COMPACTIONS_LIST_BY_USER: &str = "SELECT user_id, path, last_compacted_at, last_size, compact_count FROM memory_compactions WHERE user_id = ?1";
pub const MEMORY_COMPACTIONS_UPSERT: &str = "INSERT INTO memory_compactions (user_id, path, last_compacted_at, last_size, compact_count) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (user_id, path) DO UPDATE SET last_compacted_at = excluded.last_compacted_at, last_size = excluded.last_size, compact_count = excluded.compact_count";

// --- TASK RUNS ---
pub const TASK_RUNS_INSERT: &str =
	"INSERT INTO task_runs (task, user_id, ran_at, detail, error) VALUES (?1, ?2, ?3, ?4, ?5)";
/// Retention: the purge tick drops run rows older than the cutoff.
pub const TASK_RUNS_PRUNE: &str = "DELETE FROM task_runs WHERE ran_at < ?1";
/// Admin insight list: the newest runs with the account's email, capped by
/// the caller.
pub const TASK_RUNS_RECENT: &str = "SELECT r.id, r.task, r.user_id, u.email, r.ran_at, r.detail, r.error FROM task_runs r JOIN users u ON u.id = r.user_id ORDER BY r.id DESC LIMIT ?1";

// --- MODEL PRICING ---
pub const MODEL_PRICING_LIST: &str = "SELECT provider, model, prompt, completion, cache_read, cache_write, manual, updated_at FROM model_pricing ORDER BY provider, model";
pub const MODEL_PRICING_FIND: &str = "SELECT provider, model, prompt, completion, cache_read, cache_write, manual, updated_at FROM model_pricing WHERE provider = ?1 AND model = ?2";
pub const MODEL_PRICING_UPSERT_MANUAL: &str = "INSERT INTO model_pricing (provider, model, prompt, completion, cache_read, cache_write, manual, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7) ON CONFLICT (provider, model) DO UPDATE SET prompt = excluded.prompt, completion = excluded.completion, cache_read = excluded.cache_read, cache_write = excluded.cache_write, manual = 1, updated_at = excluded.updated_at";
/// Refreshes seeded rates only while the row is not a manual override.
pub const MODEL_PRICING_SEED: &str = "INSERT INTO model_pricing (provider, model, prompt, completion, cache_read, cache_write, manual, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7) ON CONFLICT (provider, model) DO UPDATE SET prompt = excluded.prompt, completion = excluded.completion, cache_read = excluded.cache_read, cache_write = excluded.cache_write, updated_at = excluded.updated_at WHERE model_pricing.manual = 0";
pub const MODEL_PRICING_DELETE: &str =
	"DELETE FROM model_pricing WHERE provider = ?1 AND model = ?2";

// --- PURGE JOBS ---
/// Enqueue (or re-enqueue) one target's purge job with a fresh generation.
pub const PURGE_JOB_ENQUEUE: &str = "INSERT INTO purge_jobs (kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at) VALUES (?1, ?2, ?3, ?4, 'pending', 0, NULL, ?5, NULL, ?5) ON CONFLICT (kind, target_id) DO UPDATE SET user_id = excluded.user_id, generation = excluded.generation, state = 'pending', attempts = 0, last_error = NULL, created_at = excluded.created_at, started_at = NULL, updated_at = excluded.updated_at";
/// Bulk soft-delete companion: enqueues a conversation only when that exact
/// delete timestamp is on its row, so an already-deleted id is not reset.
pub const PURGE_JOB_ENQUEUE_CONVERSATION_DELETED_AT: &str = "INSERT INTO purge_jobs (kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at) SELECT 'conversation', ?1, ?2, ?3, 'pending', 0, NULL, ?4, NULL, ?4 WHERE EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at = ?4) ON CONFLICT (kind, target_id) DO UPDATE SET user_id = excluded.user_id, generation = excluded.generation, state = 'pending', attempts = 0, last_error = NULL, created_at = excluded.created_at, started_at = NULL, updated_at = excluded.updated_at";
pub const PURGE_JOB_FIND: &str = "SELECT kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at FROM purge_jobs WHERE kind = ?1 AND target_id = ?2";
/// Restore cancels a pending conversation job in the same transaction; a
/// purging job is not cancelled (and the restore statement refuses it).
pub const PURGE_JOB_CANCEL_CONVERSATION_RESTORED: &str = "UPDATE purge_jobs SET state = 'cancelled', updated_at = ?3 WHERE kind = 'conversation' AND target_id = ?1 AND user_id = ?2 AND state = 'pending' AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NULL)";
/// Restore cancels a pending artifact job in the same transaction; a purging
/// job is not cancelled (and the restore statement refuses it).
pub const PURGE_JOB_CANCEL_ARTIFACT_RESTORED: &str = "UPDATE purge_jobs SET state = 'cancelled', updated_at = ?3 WHERE kind = 'artifact' AND target_id = ?1 AND user_id = ?2 AND state = 'pending' AND EXISTS (SELECT 1 FROM artifacts a WHERE a.id = ?1 AND a.user_id = ?2 AND a.deleted_at IS NULL)";
/// Due conversation purge jobs: purging ones retry regardless of age; pending
/// ones join the conversation's own deletion timestamp so a backdated row is
/// eligible without touching the job row.
pub const PURGE_JOBS_DUE_CONVERSATIONS: &str = "SELECT p.kind, p.target_id, p.user_id, p.generation, p.state, p.attempts, p.last_error, p.created_at, p.started_at, p.updated_at FROM purge_jobs p JOIN conversations c ON c.id = p.target_id WHERE p.kind = 'conversation' AND c.user_id = p.user_id AND c.deleted_at IS NOT NULL AND (p.state = 'purging' OR (p.state = 'pending' AND c.deleted_at < ?1))";
pub const PURGE_JOBS_DUE_ARTIFACTS: &str = "SELECT p.kind, p.target_id, p.user_id, p.generation, p.state, p.attempts, p.last_error, p.created_at, p.started_at, p.updated_at FROM purge_jobs p JOIN artifacts a ON a.id = p.target_id WHERE p.kind = 'artifact' AND a.user_id = p.user_id AND a.deleted_at IS NOT NULL AND (p.state = 'purging' OR (p.state = 'pending' AND a.deleted_at < ?1))";
/// Deleted projects lose their row at delete time; the job's own timestamp
/// carries the retention window for folder removal.
pub const PURGE_JOBS_DUE_PROJECTS: &str = "SELECT kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at FROM purge_jobs WHERE kind = 'project' AND (state = 'purging' OR (state = 'pending' AND created_at < ?1))";
/// Claims a due conversation job into `purging` (or touches a retry). A
/// pending claim rechecks that the target is still soft-deleted and expired;
/// a purging job is past restore.
pub const PURGE_JOB_CLAIM_CONVERSATION: &str = "UPDATE purge_jobs SET state = 'purging', started_at = COALESCE(started_at, ?4), attempts = attempts + 1, updated_at = ?4 WHERE kind = 'conversation' AND target_id = ?1 AND user_id = ?2 AND generation = ?3 AND (state = 'purging' OR (state = 'pending' AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NOT NULL AND c.deleted_at < ?5)))";
pub const PURGE_JOB_CLAIM_ARTIFACT: &str = "UPDATE purge_jobs SET state = 'purging', started_at = COALESCE(started_at, ?4), attempts = attempts + 1, updated_at = ?4 WHERE kind = 'artifact' AND target_id = ?1 AND user_id = ?2 AND generation = ?3 AND (state = 'purging' OR (state = 'pending' AND EXISTS (SELECT 1 FROM artifacts a WHERE a.id = ?1 AND a.user_id = ?2 AND a.deleted_at IS NOT NULL AND a.deleted_at < ?5)))";
pub const PURGE_JOB_CLAIM_PROJECT: &str = "UPDATE purge_jobs SET state = 'purging', started_at = COALESCE(started_at, ?3), attempts = attempts + 1, updated_at = ?3 WHERE kind = 'project' AND target_id = ?1 AND generation = ?2 AND (state = 'purging' OR (state = 'pending' AND created_at < ?4))";
pub const PURGE_JOB_FAIL: &str = "UPDATE purge_jobs SET last_error = ?4, updated_at = ?5 WHERE kind = ?1 AND target_id = ?2 AND generation = ?3 AND state = 'purging'";
/// Final deletion of a claimed job; requires the claimed generation and state.
pub const PURGE_JOB_DELETE_CLAIMED: &str = "DELETE FROM purge_jobs WHERE kind = ?1 AND target_id = ?2 AND user_id = ?3 AND generation = ?4 AND state = 'purging'";
/// Stale job cleanup: targets that disappeared outside the state machine and
/// cancelled jobs from a restore are safe to drop because generations are
/// opaque random tokens.
pub const PURGE_JOBS_DELETE_MISSING_CONVERSATIONS: &str = "DELETE FROM purge_jobs WHERE kind = 'conversation' AND NOT EXISTS (SELECT 1 FROM conversations c WHERE c.id = purge_jobs.target_id)";
pub const PURGE_JOBS_DELETE_MISSING_ARTIFACTS: &str = "DELETE FROM purge_jobs WHERE kind = 'artifact' AND NOT EXISTS (SELECT 1 FROM artifacts a WHERE a.id = purge_jobs.target_id)";
pub const PURGE_JOBS_DELETE_CANCELLED: &str = "DELETE FROM purge_jobs WHERE state = 'cancelled'";
pub const PURGE_JOB_EXISTS: &str = "SELECT count(*) FROM purge_jobs WHERE kind = ?1 AND target_id = ?2 AND state IN ('pending', 'purging')";
/// Final per-conversation deletes: each is guarded by the owned, still
/// soft-deleted conversation so a live row can never lose children.
pub const ATTACHMENTS_PURGE_BY_CONVERSATION: &str = "DELETE FROM message_attachments WHERE conversation_id = ?1 AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NOT NULL)";
pub const MESSAGES_PURGE_BY_CONVERSATION: &str = "DELETE FROM messages WHERE conversation_id = ?1 AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NOT NULL)";
pub const COMPACTIONS_PURGE_BY_CONVERSATION: &str = "DELETE FROM conversation_compactions WHERE conversation_id = ?1 AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NOT NULL)";
pub const MEMORY_PROGRESS_PURGE_BY_CONVERSATION: &str = "DELETE FROM memory_progress WHERE conversation_id = ?1 AND EXISTS (SELECT 1 FROM conversations c WHERE c.id = ?1 AND c.user_id = ?2 AND c.deleted_at IS NOT NULL)";
pub const CONVERSATIONS_PURGE_ONE: &str =
	"DELETE FROM conversations WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NOT NULL";
pub const ARTIFACTS_PURGE_ONE: &str =
	"DELETE FROM artifacts WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NOT NULL";

// --- LIFECYCLE CLEANUP ---
pub const SESSIONS_PURGE_EXPIRED: &str = "DELETE FROM user_sessions WHERE expires_at < ?1";
pub const REFRESH_TOKENS_PURGE_EXPIRED: &str = "DELETE FROM refresh_tokens WHERE expires_at < ?1";
pub const MEMORY_COMPACTIONS_DELETE: &str =
	"DELETE FROM memory_compactions WHERE user_id = ?1 AND path = ?2";
pub const MEMORY_PROGRESS_DELETE_MISSING_ALL: &str = "DELETE FROM memory_progress WHERE NOT EXISTS (SELECT 1 FROM conversations c WHERE c.id = memory_progress.conversation_id)";
/// Orphan-folder scanner existence checks (any deleted_at state keeps a
/// folder until its purge job removes it).
pub const CONVERSATIONS_EXISTS_BY_ID: &str = "SELECT count(*) FROM conversations WHERE id = ?1";
pub const PROJECTS_EXISTS_BY_ID: &str = "SELECT count(*) FROM projects WHERE id = ?1";
pub const ARTIFACTS_EXISTS_BY_ID: &str = "SELECT count(*) FROM artifacts WHERE id = ?1";

// --- MESSAGE ATTACHMENTS ---
/// Ownership/live guard: the conversation belongs to `?3` and the message
/// belongs to that conversation.
pub const ATTACHMENTS_INSERT: &str = "INSERT INTO message_attachments (message_id, id, user_id, conversation_id, size, created_at, media_type, file_name) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 WHERE EXISTS (SELECT 1 FROM conversations WHERE id = ?4 AND user_id = ?3 AND deleted_at IS NULL) AND EXISTS (SELECT 1 FROM messages WHERE id = ?1 AND conversation_id = ?4)";
/// Attachment rows read through the caller's owned, live conversation.
pub const ATTACHMENTS_LIST_BY_CONVERSATION: &str = "SELECT a.message_id, a.id, a.user_id, a.conversation_id, a.size, a.created_at, a.media_type, a.file_name FROM message_attachments a JOIN conversations c ON c.id = a.conversation_id WHERE a.conversation_id = ?1 AND a.user_id = ?2 AND c.user_id = ?2 AND c.deleted_at IS NULL ORDER BY a.rowid";
/// One attachment read through the caller's owned, live conversation.
pub const ATTACHMENTS_FIND_BY_ID: &str = "SELECT a.message_id, a.id, a.user_id, a.conversation_id, a.size, a.created_at, a.media_type, a.file_name FROM message_attachments a JOIN conversations c ON c.id = a.conversation_id WHERE a.id = ?1 AND a.user_id = ?2 AND c.user_id = ?2 AND c.deleted_at IS NULL";

// --- PROVIDER KEYS ---
// The api_key column is never selected by an API path.
pub const PROVIDER_KEYS_UPSERT: &str = "INSERT INTO provider_keys (user_id, provider, api_key, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_id, provider) DO UPDATE SET api_key = excluded.api_key, updated_at = excluded.updated_at";
pub const PROVIDER_KEYS_FIND: &str = "SELECT user_id, provider, api_key, updated_at FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_DELETE: &str =
	"DELETE FROM provider_keys WHERE user_id = ?1 AND provider = ?2";
pub const PROVIDER_KEYS_LIST_PROVIDERS: &str =
	"SELECT provider FROM provider_keys WHERE user_id = ?1";
pub const PROVIDER_KEYS_COUNT_OTHER: &str =
	"SELECT COUNT(*) FROM provider_keys WHERE user_id = ?1 AND provider <> ?2";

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
