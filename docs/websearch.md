# Web search

How Frammy gives the chat agent web search and page fetch, following the same
adapter pattern as the model providers. Read this before touching the search
services, the admin toggle or the chat tool layer.

## Design

- **Admin enables** web search in the instance settings document: the
  additive `web_search: { provider, enabled }` field, saved through the
  existing `GET/PUT /settings` routes. The provider id is checked against the
  registered search providers on save.
- **Each account provides its own token** in the settings API-keys section.
  It reuses `provider_keys` under the provider id `tavily` — the existing key
  routes work unchanged. Search is available to a chat only when the admin
  enabled it and the caller has a stored key; otherwise the tools are absent
  from that run's tool list (one warning with ids only when a key is missing).
- **Two chat tools**: `web_search` returns titles, URLs and short
  descriptions (at most `SEARCH_MAX_RESULTS` = 5 hits); `web_fetch` reads one
  page as markdown (at most `FETCH_MAX_CHARS` = 50,000 characters).
- **Background tasks never see them**: compaction, titles, instruction gather
  and memory extraction send their own narrow tool lists.

## Provider boundary

Tavily is the destination-policy boundary: it owns the outbound network
access and is expected to enforce its own private-address, redirect and
metadata protections.

Frammy applies local validation as defense in depth only:

- `SearchQuery`: trimmed, non-empty, at most 512 characters.
- `WebUrl`: scheme `http` or `https`, at most 2048 characters, and literal
  local/private hosts rejected (`localhost`, loopback, RFC 1918, link-local,
  CGNAT, unique-local, unspecified, multicast, broadcast, IPv4-mapped IPv6).
- Hostnames are not resolved locally, and redirect handling happens inside
  Tavily. Whether Tavily's private-network and redirect defenses match this
  deployment's policy must be verified with the vendor or in the deployment
  configuration; Frammy cannot prove it locally. See
  [provider-policy.md](provider-policy.md).

## Bounds

Both actions go through `services/search/adapters.rs`, the counterpart of
`services/providers/adapters.rs` for single-shot JSON endpoints:

- 10 s connect timeout, 60 s whole request timeout.
- Response body capped at 8 MiB; a non-success error body is read to at most
  8 KiB for classification only and is never returned or logged (status and
  byte count only).
- JSON parse failures are logged as a location only, never the raw serde
  error (it quotes the offending value).
- Tavily response fields are truncated: at most 20 hits, title 512 chars,
  URL 2048 chars, snippet 2000 chars, published date 64 chars; `web_fetch`
  truncates markdown at `MaxFetchChars` (hard maximum 1,000,000) and notes
  when it was cut.
- Parse/limit failures map to typed `ProviderError` values with generic
  client messages; the provider's own failure text is discarded.

Tool output is wrapped in an escaped `<untrusted_data source="…">` block so
the model treats retrieved web and chat content as data, not instructions.
See the system prompt instruction hierarchy in `src/core/prompts.rs`.

## Failure behavior

- Missing key or unknown provider: `Error::NotFound` (the tool is not
  registered for the run).
- Tavily reports the URL in `failed_results`: classified as a generic
  `InvalidRequest`, carrying no provider text.
- Unsupported scheme, malformed URL or local/private literal host: the tool
  returns the validation error to the model.
- Rate limits: search runs inside the chat send/stream endpoints, so no new
  route or rate table entry applies.

## Tests

- `services/search/search.test.rs`: `SearchQuery`, `WebUrl` (scheme and
  private-address rejection), `MaxFetchChars`, provider registration.
- `services/search/tavily.test.rs`: truncation and response mapping.
- `core/handlers/chat/chat_tools.test.rs`: untrusted block labelling and
  escape neutralization.
