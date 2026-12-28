# Usage accounting

How frammy tracks tokens and spending per message, per provider and per
month, using only the API keys the user already stores. Read this before
touching the usage panel, the provider adapters or the messages schema.
Defines what each provider actually reports, where usage is captured and
stored, who supplies pricing, and what the panel draws.

## Why

Costs on a self-hosted workspace should be visible to the person paying for
them, computed from data the providers hand out on the normal inference key —
never management keys. Two sources combine:

- **Per-request data** arrives free inside the stream every provider already
  sends, or (Runware) inside the task response. No extra calls.
- **Account totals** are a separate, optional read per provider. Not every
  provider exposes one; the panel degrades cleanly to per-message data.

Nothing here relies on the user estimating costs. Pricing is prefilled from
the providers' public model lists where they publish it, and the admin fills
gaps or overrides in the admin settings. That is an admin decision, not a
user assumption.

## What each provider supplies

| Provider | Tokens per request | Cost per request | Account totals |
| --- | --- | --- | --- |
| OpenRouter | prompt / completion / cached / reasoning | exact USD in the stream | `GET /key` (USD spent, limit) |
| CommandCode | prompt / completion (OpenAI shape) | none — meters plan credits, publishes no rates | none — only chat, responses, messages, models, systemone |
| Runware | none (image/video tasks) | exact USD with `includeCost: true` | `accountManagement` task: balance, rolling credits + requests |

So: tokens from both chat providers, spend from OpenRouter and Runware.
CommandCode's spend is computed locally from the admin pricing table; it is
an estimate by nature, and the panel marks computed costs as such.

## Capture

One capture point, in `adapters.rs`. The OpenAI-compatible wire ends every
stream with an extra chunk that carries the `usage` object (OpenRouter and
CommandCode both send it with no opt-in; the usage chunk repeats the
`finish_reason` on a content-free delta, so it is an accounting frame, not a
second terminal event).

The terminal `ProviderEvent::Done` grows an optional `usage` field instead of
adding a new event variant — one terminal event stays one terminal event:

```rust
Done {
    tool_calls: Vec<ToolCall>,
    finish_reason: Option<String>,
    usage: Option<Usage>,   // tokens + optional cost
}
```

`Usage` is `{ prompt_tokens, completion_tokens, cached_tokens: Option<u64>,
cost: Option<f64> }`. Cost is USD for the whole request, as reported.

The state machine must defer the terminal event. Today `finish_reason`
emits `Done` immediately; the usage chunk arrives after it. New rule: record
`finish_reason` in state, emit `Done` when the *first* usage-bearing chunk
arrives (OpenRouter and CommandCode always send one), or when the stream ends
(`[DONE]`/EOF) without one — usage then stays `None`. Callers that stop
reading at `Done` keep working; callers that want usage read until the stream
closes only when it exists. Note OpenRouter streams already carry a second
`finish_reason` frame today; treating it as an accounting frame removes that
quirk.

Errors mid-stream are unchanged: an error chunk stays terminal, usage is
`None`, nothing is billed into the panel for failed rounds.

## Storage

Migration on `messages`: four nullable columns on the assistant rows —
`prompt_tokens INTEGER`, `completion_tokens INTEGER`, `cached_tokens
INTEGER`, `cost_usd REAL`. User, system and tool rows keep them NULL; the
columns ride on the message row so a deleted message takes its usage with it.

Provider and model live on `conversations`, so the panel joins
messages → conversations for provider grouping; no duplication on every
row. If per-message model switching ever lands, revisit this.

Cost at save time (`persist_assistant_reply` / the tool loop's insert path):

1. Provider reported a cost (OpenRouter stream, later Runware
   `includeCost`) → store it as-is.
2. No reported cost but the pricing table has rates for the model → compute
   `prompt·prompt_rate + completion·completion_rate + cached·cache_rate`
   and store it.
3. Neither → store NULL.

Cost is frozen at save time on purpose: it reflects the rates in effect when
the message was made. Later admin price edits do not rewrite history. The
panel shows computed costs with the same weight as reported ones but flags
the estimate in the UI copy.

## Pricing

New table `model_pricing(provider, model, prompt, completion, cache_read,
cache_write, updated_at)`, USD per 1M tokens, all fields nullable — rates
and the table itself are optional per model.

- **Seed**: OpenRouter's `/models` already carries per-token pricing (the
  adapter parses it today); the seeding writes those rates into the table on
  the admin's explicit model-list refresh (`POST
  /admin/providers/{provider}/models/refresh`), for the provider's selected
  models only. The ordinary `GET /providers/{provider}/models` read is
  read-only and never writes the shared table. CommandCode publishes no
  per-request rates, Runware's list carries none — their rows start empty.
- **Admin**: CRUD in the admin settings next to the provider config. An
  override wins over the seeded rate; a manually filled model is marked as
  manually priced so seeds never clobber it.

## Account totals

A capability on the provider trait, defaulting to "unsupported":

```rust
/// Current account spend for the stored key, when the provider exposes it.
/// `None` means the provider has no such endpoint.
async fn account_usage(&self, api_key: &ProviderApiKey) -> Result<Option<AccountUsage>>;
```

`AccountUsage` is `{ balance: Option<f64>, spent_total: f64, spent_month:
Option<f64>, limit: Option<f64> }`, currency USD. OpenRouter implements it
with `GET /key` (`usage` + `limit`); Runware with the `accountManagement`
`getDetails` task (`balance` + rolling `usage`); CommandCode inherits the
default `None`. The admin settings page may surface the badge where a
provider reports it; the usage panel does not require it.

## The panel

One new API endpoint, e.g. `GET /api/usage?months=N`, returning per month ×
provider: token totals and cost totals, from a single query over
messages (assistant rows, non-NULL usage) joined to conversations, grouped
with `strftime('%Y-%m', created_at)`. A plain index on
`messages (created_at)` — the existing `idx_messages_conversation` already
serves the join — is enough at self-hosted scale. No rollup table.

The frontend shows, all through i18n keys:

1. **Token chart** — per month, stacked by provider where the provider
   reports tokens (CommandCode, OpenRouter). Runware contributes no tokens;
   its bar is absent, not zero-padded.
2. **Spend chart** — per month, stacked by provider, mixing reported and
   computed costs. Free models contribute zero cost and still show tokens.
3. **Provider list** — under the charts, one row per provider used: months
   with activity, token totals, spend totals, and a reported/computed marker
   per cost figure where the source differs.

Empty states say what is missing and why ("this provider does not report
spend; rates are set in admin settings"), never a silent zero.

## Background tasks: the usage_events ledger

Chat usage rides on `messages` because a chat round has a message row. The
background model calls do not — title generation, compaction, instruction
gathering, model verification and memory extraction consume a `stream_chat`
round and produce no row to hang tokens on. Their usage is recorded in the
`usage_events` ledger (migration 0005): one row per call with the provider,
model, tokens, cost (same `resolve_cost` priority: reported → pricing table
→ none) and a `task_type` tag — `chat`, `compaction`, `title`, `memories`,
`instruction`, `verification`.

- The capture point is the same `ProviderEvent::Done` usage object; before
  the ledger these callers read the stream and threw it away.
- A stream that ends without a usage object records nothing (the
  failed-round rule).
- Chat rows keep no tag on `messages`; the report labels them `chat` at
  query time. The ledger only ever holds the other five, so nothing is
  counted twice.
- The usage panel's stacked charts segment by `task_type` (the
  `USAGE_MONTHLY_BY_TASK` query: `messages` rows labeled `chat` UNION ALL
  the ledger, grouped month × task). The provider totals union the same
  ledger the same way (`USAGE_MONTHLY_BY_PROVIDER`), so a task round
  appears under the provider that served it. The task query filters on the
  `YYYY-MM` month key itself, so its window parameter is a month key, not
  an RFC-3339 timestamp.

## Later: image generations

Not built now — image models are filtered out of the model lists today.
When they land, Runware image tasks get `includeCost: true` in the request
body and the returned cost is stored on the generation's message row with
tokens NULL. The panel queries the same columns unchanged, which is why the
usage data lives on messages instead of a separate table. Other image
providers get the same treatment as any new provider: implement the pieces
they can, inherit `None` for the rest.
