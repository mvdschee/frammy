# Web search — adapter design like providers

> This plan is the in-repo working doc: copy it to `docs/websearch.md` in Part 0 and keep referring to it there.
>
> **Deviations from the original plan, during implementation:**
> - Part 4.3: no separate `WebSearchSection.vue` — the web search switch lives in `ProviderConfigForm.vue` as a section underneath the provider rows, so it rides the same Save button and dirty tracking (a separate component would have needed its own duplicate of the switch styles and a hand-wired dirty flag).
> - Key namespaces: `provider_keys` is keyed by `(user_id, provider_id)`. If a chat provider ever offers search under a *different* key, the search side registers under its own id and gets its own key row — see DECISIONS.md.

## Goal

Add web search to frammy following the provider adapter pattern:

- **Admin enables** the web-search provider (a new "Web search" section underneath the provider list in admin settings).
- **User provides the token** (Tavily key), stored like every other provider key in `provider_keys` — reused, no new table, no new key endpoints.
- **Two chat tools**: `web_search` (returns titles + descriptions) and `web_fetch` (reads one page as markdown).
- Provider: Tavily only, ported from `.local/tavily.rs` (the demo's types don't exist yet; it's a starting sketch, not drop-in code).

**Non-goals**: answer summarization, domain include/exclude filters, date filters, search depth choice, multi-URL fetch, more than one search provider (but the enum leaves room).

## Design

Mirror `src/services/providers/` exactly:

- A closed enum `RegisteredSearchProvider { Tavily }` with `for_id(&ProviderId, &ProviderApiKey)` matching `"tavily"` — same dispatch style as `RegisteredProvider::for_id` (enum + match, not trait objects at the boundary).
- A `SearchProvider` trait with `search` / `fetch`, implemented by the enum via match — same as the `Provider` trait in `services/providers/mod.rs`.
- Enablement goes in the one JSON settings blob (`instance_kv`, key `settings`) as an additive field: no migration. Token reuses the `provider_keys` table with provider id `"tavily"` — the existing `PUT/DELETE /providers/{provider}/key` and `GET /providers/keys` handlers work unchanged (`ProviderId::try_new("tavily")` already validates).
- The two actions surface only as chat tools. Background tasks (compaction, titles, memory extraction) never see them — they already send narrow tool lists.
- **No new HTTP routes** → no `rule_for` entries needed in `services/web/rate_limit.rs` (call this out explicitly when reviewing).

Review-rules compliance baked in: validated types at the parse boundary (`SearchQuery`, `WebUrl`), no content in log lines (the demo's `Error::Api` carries a response body — fine for the model-facing `tool error:` message, but never `tracing` it), secrets go through `ProviderApiKey` (existing `safe_newtype!`, `expose()` only at the HTTP call), reqwest errors logged as status codes.

## Part 0 — Paperwork

1. Copy this plan into the repo as `docs/websearch.md` (working doc; delete or archive when the feature ships).
2. Add a `DECISIONS.md` entry (2026-12-21): "Web search follows the provider adapter pattern (closed enum + `for_id`), Tavily first; admin toggle is a separate settings section, user token reuses `provider_keys`." Alternatives: trait-object registry, dedicated search-provider table.
3. `Cargo.toml`: add `url = "2"` (the demo's `url::Url` for page/extract URLs).

## Part 1 — Core search provider module (`src/services/search/`)

**`src/services/search/mod.rs`** — public surface, shared types, following `services/providers/mod.rs` style:

- `pub enum RegisteredSearchProvider { Tavily }` + `pub fn for_id(&ProviderId, &ProviderApiKey) -> Result<Self>` matching `"tavily"`, else `Error::NotFound("unknown or unconfigured search provider …")`. Comment block like `providers/mod.rs:28-34`: adding a provider = new file + enum variant + `for_id` arm.
- `pub trait SearchProvider`:
  - `fn search(&self, query: &SearchQuery, opts: &SearchOptions) -> impl Future<Output = Result<SearchOutcome>> + Send`
  - `fn fetch(&self, url: &WebUrl, max_chars: MaxFetchChars) -> impl Future<Output = Result<Page>> + Send`
  - `impl SearchProvider for RegisteredSearchProvider` via match.
- Shared types (services-level, plain types like `ToolDef` — the `/core` no-plain-types rule does not apply here, but construction still validates where it matters):
  - `SearchQuery` — newtype over String, `try_new` trims, non-empty, ≤ 512 chars.
  - `WebUrl` — newtype wrapping `url::Url`, `try_new` parses **and** restricts scheme to http/https (construction is validation; `Display` for wire use). No `From<String>` side door.
  - `SearchOptions { max_results: u8 }` — built from one const (see Part 3), no user-facing knobs yet.
  - `SearchHit { title: String, url: String, snippet: String, published: Option<String> }`, `SearchOutcome { hits: Vec<SearchHit> }` (drop the demo's `answer` field).
  - `Page { url: String, markdown: String, truncated: bool }` plus the `MaxFetchChars` cap type so the truncation rule can't be bypassed at the call site.
- `search`/`fetch` keep the module a thin adapter boundary; the tool layer (Part 3) owns output formatting.

**`src/services/search/tavily.rs`** — port of `.local/tavily.rs`, reworked:

- `pub struct Tavily { http: reqwest::Client, key: ProviderApiKey }` — key consumed via `expose()` only inside request construction (grep `expose` must find it); no `from_env`.
- `search()` → POST `/search` (bearer auth, JSON body). Body: `query`, `max_results`; `search_depth: "basic"`, `include_answer: false`, `include_raw_content: false`, omit domain/date fields. Map `results` → `Vec<SearchHit>`.
- `extract()` (private) → POST `/extract` with one URL, `extract_depth: "basic"`, `format: "markdown"`, `include_images: false`. `fetch()` takes the first result; if Tavily reports it under `failed_results` instead, return `Err` with the failed-entry error text (no chunking loop needed — drop `MAX_URLS_PER_EXTRACT`).
- `Error` enum as in the demo minus `MissingKey`/`from_env` (keep `Api { status, body }`, `Decode`, `Transport`). `Error::Api`'s body flows back to the model as a tool error but must never appear in a `tracing` line.
- Keep `truncate` (char-boundary safe) + its two tests, and the `post` helper with `bearer_auth`.

Unit tests: `truncate` char boundary (from demo), `SearchQuery::try_new` (empty/trim/512), `WebUrl::try_new` (http/https ok, `ftp:`/garbage rejected), `for_id` accepts `"tavily"` and rejects unknown ids.

## Part 2 — Instance settings: the admin toggle

**`src/core/models/settings.rs`** — additive field on the settings blob (the comment at `settings.rs:178-179` says exactly this):

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchSettings {
    pub provider: ProviderId,   // "tavily"
    pub enabled: Enabled,
}
```

- `InstanceSettings` gains `#[serde(default, skip_serializing_if = "Option::is_none")] pub web_search: Option<WebSearchSettings>` (absent = off, old blobs keep reading).
- `is_empty()` also requires `self.web_search.is_none()`.
- Validate the provider id when the admin saves: in `core/handlers/instance_settings.rs::update_settings`, a `web_search` provider must be a known search-provider id — a `RegisteredSearchProvider::known_id(&ProviderId) -> bool` helper on the enum. The type alone can't know the provider set, so this is a deliberate handler-level rule; say so in a comment.
- `web_search` rides the existing GET/PUT `/api/v1/settings` — no route, no migration, no rate-limit change.

**`src/core/handlers/instance_settings.rs`** — add a loader for chat:

```rust
pub fn load_web_search(db) -> Result<Option<ProviderId>>
```

Returns the provider id only when `web_search.enabled` (reads settings the same way `get_settings` does).

## Part 3 — Chat tools

**`src/core/handlers/chat_tools.rs`**:

- `ToolContext` gains `pub search: Option<RegisteredSearchProvider>` (enum is `Clone`: reqwest Client is cheaply clonable).
- New consts mirroring `READ_MAX_BYTES` style: `SEARCH_MAX_RESULTS: u8 = 5` and `FETCH_MAX_CHARS: usize = 50_000`.
- `web_tools() -> Vec<ToolDef>`:
  - `web_search` — `{ query: string (required) }`, description: "Searches the web; returns titles, URLs and short descriptions."
  - `web_fetch` — `{ url: string (required) }`, description: "Fetches a web page and returns its content as markdown."
- `registered_tools(ctx)`: `if ctx.search.is_some() { tools.extend(web_tools()) }` — the tool list the model sees reflects availability, so it never calls a tool that can't run.
- `execute_web_tool(call: &ToolCall, ctx: &ToolContext) -> Result<ToolOutput>` — async, pure IO (no `spawn_blocking`, unlike the filesystem tools):
  - `web_search`: `require_string_arg` → `SearchQuery::try_new` → `provider.search(...)` → `ToolOutput::Text`, one block per hit: `title\nurl\nsnippet\n\n` (published date appended when present).
  - `web_fetch`: `require_string_arg` → `WebUrl::try_new` → `provider.fetch(url, MaxFetchChars)` → markdown text; when `truncated`, append a one-line note.
  - Errors: same convention as the loop's fallback — text back to the model, never to the client.

**`src/core/handlers/chat.rs`** (tool loop, around lines 541 and 718):

- Where `tool_ctx` is built: load `instance_settings::load_web_search(&db)`; if `Some(provider_id)`, load the user's key via `providers::load_key(&db, user_id, provider_id)` and build `RegisteredSearchProvider::for_id(provider_id, key)`; key missing or construction failed → `None` (tool silently absent, one `tracing::warn!` with ids only).
- In the per-call execution arm, branch before the `spawn_blocking`:

```rust
let executed = if matches!(call.name.as_str(), "web_search" | "web_fetch") {
    chat_tools::execute_web_tool(&call_owned, &tool_ctx).await
} else {
    spawn_blocking(move || chat_tools::execute_tool(&call_owned, &tool_ctx))
        .await
        .unwrap_or_else(|e| Err(Error::Chat(format!("tool task failed: {e}"))))
};
```

**Do not touch**: `execute_memory_tool` / `memory_extract.rs` / compaction / titles — background paths never get web tools.

## Part 4 — Frontend

1. **`frontend/src/shared/config/providers.ts`**: export a separate constant so tavily never leaks into provider model pickers:
   ```ts
   export const SEARCH_PROVIDER_OPTIONS = [{ id: "tavily", label: "Tavily" }]
   ```
   Do **not** add it to `PROVIDER_OPTIONS` (the admin provider list must not grow a tavily card).
2. **User key row** — `frontend/src/features/settings/components/sections/ApiKeysSection.vue`: render a Tavily row from `SEARCH_PROVIDER_OPTIONS`, same `listKeys` / `setKey` / `deleteKey` calls (the backend already accepts `"tavily"` as a provider id). Label via i18n.
3. **Admin section** — in the admin settings page that renders `ProviderConfigForm.vue`, add a `WebSearchSection.vue` underneath: enabled switch + hint "users provide their own Tavily key in settings → API keys". Saves into the settings document as `web_search: { provider: "tavily", enabled }`.
4. **`frontend/src/features/admin/api/settings.ts`**: add `web_search?: { provider: string; enabled: boolean }` to `SettingsDto` and send it on update (full-document PUT, existing pattern).
5. **i18n** — `frontend/src/i18n/lang/{en,nl,id}.json`: `admin.webSearch` (title, enable hint) and the Tavily key-row label.

## Part 5 — Verification

1. `make check` (fmt + clippy + tests) — green, including the new search-module unit tests.
2. `cargo test` targeted: `services::search` module tests.
3. Manual flow (what only you can judge):
   - Admin off → model's tool list has no web tools; asking it to search says it can't.
   - Admin on, user key absent → same; one `warn` in the log with ids only.
   - Admin on, key set → model calls `web_search`, gets titles/descriptions; calls `web_fetch` on a hit's URL, gets markdown; `web_fetch` on `ftp://…` returns the scheme error.
   - Old settings blobs (no `web_search` field) still load; `is_empty` still deletes an all-default document.
4. Network calls are not unit-tested — if you want a live probe, a throwaway script in `.local/` using the demo's shape, not a test suite.
5. State plainly what wasn't verified: rate limiting untouched (no new routes), key storage path unchanged (existing handlers), non-Tavily providers are future work.

## File inventory

| File | Change |
|---|---|
| `Cargo.toml` | + `url = "2"` |
| `src/services/search/mod.rs` | new — enum, `for_id`, trait, shared types |
| `src/services/search/tavily.rs` | new — ported from `.local/tavily.rs` |
| `src/core/models/settings.rs` | + `WebSearchSettings`, `web_search` field, `is_empty` |
| `src/core/handlers/instance_settings.rs` | + save-time provider check, `load_web_search` |
| `src/core/handlers/chat_tools.rs` | + consts, `web_tools()`, `execute_web_tool`, `ToolContext.search` |
| `src/core/handlers/chat.rs` | build search provider into `tool_ctx`; async branch in tool loop |
| `frontend/src/shared/config/providers.ts` | + `SEARCH_PROVIDER_OPTIONS` |
| `frontend/src/features/settings/components/sections/ApiKeysSection.vue` | + Tavily key row |
| `frontend/src/features/admin/components/WebSearchSection.vue` | new — admin toggle |
| `frontend/src/features/admin/api/settings.ts` | + `web_search` in `SettingsDto` |
| `frontend/src/i18n/lang/{en,nl,id}.json` | + strings |
| `docs/websearch.md` | new — this plan (Part 0) |
| `DECISIONS.md` | + entry (Part 0) |
