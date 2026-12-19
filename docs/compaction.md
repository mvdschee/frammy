# Context compaction

How large conversations are kept affordable without losing the details that
matter. Read this before touching compaction code. Defines the budget model,
what survives a compaction, the two execution paths, key-moment flagging,
what the model and the user see afterwards, and the retrieval tool that
makes the loss recoverable.

## Why

Every turn re-sends the whole message list, so cost grows with conversation
age. Compaction trades raw history for a dense summary. The chat keeps going at
a fraction of the tokens, while decisions, constraints, references and open
threads survive.

Compaction is a **view transformation, not a deletion**. Raw messages always
stay in the `messages` table; only what is sent to the model changes. Every
compaction is therefore re-doable and auditable.

## Token accounting

```
budget = context_window − response_reserve − system_prompt_overhead
```

- `response_reserve`: 20% of the context window, floored at 4k tokens.
- `system_prompt_overhead`: system prompt, tool definitions and the summary
  template. Measured, not guessed, once tool schemas are fixed.
- Without a provider tokenizer, estimate the live message list as `chars / 4`.
  Good enough for threshold decisions.

Two thresholds on the estimated token count:

- **Soft cap: 70% of budget.** Background compaction becomes _eligible_.
  Nothing user-visible; the chat is not slowed down.
- **Hard cap: 90% of budget.** Compaction is _required_ before the next turn.
  The user is told explicitly that the chat needs compaction, with a
  "Compact now" action. A conversation at the hard cap never sends an
  un-compacted turn to the provider.

## What gets preserved

Two rules govern everything:

1. **Never summarize the load-bearing tail.** The recency window (the last 6
   turns, or the last 25% of the budget, whichever is smaller) plus the system
   prompt pass through verbatim.
2. **The summary is a structured document, not prose.** The compaction model
   fills a fixed template:

```
GOAL:        the task the conversation is about, and the definition of done
CONSTRAINTS: preferences, rules, rejected options, and their reasons
DECISIONS:  what was decided, when, and why (with alternatives considered)
ARTIFACTS:  files, ids, paths, urls and versions referenced or changed
OPEN:       unfinished work, next steps, and anything the user asked to remember
ANCHORS:    numbers, versions, paths, error strings and verbatim instructions
           that must survive: reproduce them exactly, paraphrase nothing
```

Everything the template has no slot for is droppable prose. Numbers, versions,
paths, error strings and verbatim user instructions survive verbatim; the prose
around them may shrink to a sentence.

Additional loss rules:

- **Reasoning is display-only.** The `reasoning` column
  (`migrations/0013_message_reasoning.sql`) is never sent to the compaction
  model and never summarized.
- **Tool-call rounds collapse** to one line:
  `assistant requested X(args) → result: Y (status)`, unless the tool output
  is a decision input (a test result, a review comment, a price), then the
  payload is kept.
- **Attachments are referenced, not inlined**
  (`image: screenshot.png (image/png, 85.5kb)`); the model re-reads them from
  storage if it needs them.
- **Re-compaction keeps anchors.** The previous summary is an input like any
  other: its ANCHORS must reappear, and a new summary never drops a still-open
  thread.

## Path A: background compaction (idle conversations)

The cheap path. Runs only when nobody is waiting, so it uses the **quality
tier**: full template, normal effort, no time pressure.

Scheduler rules:

- **Skip anything under the soft cap.** A conversation below 70% of its budget
  is never compacted, whatever its age. Most conversations never pay for
  compaction at all.
- A conversation is _stale_ when `updated_at` is older than the idle threshold
  (default: 30 min) and its last message is an assistant turn.
- A _finished_ conversation (explicit done state, or closed by the user) is
  compacted once, at the moment it finishes, and never again.

Worked example:

```
example_chat — model context window: 200,000 tokens

budget            = 200,000 − 40,000 (reserve) − 3,000 (overhead)
                  = 157,000 tokens
soft cap (70%)   = 109,900 tokens
hard cap (90%)   = 141,300 tokens
recency window   = min(last 6 turns, 39,250 tokens)

a 35-message technical session quickly reaches ~100k tokens: right at the
soft cap, where this algorithm kicks in.
```

The scheduler is the only actor here: it picks stale conversations over the
soft cap, compacts them at quality tier, and moves on. A user returning to a
compacted chat sees the summary at the top and the verbatim recency window
below; nothing they wrote is lost.

## Path B: fast compaction (the chat is live)

The fast path, because someone is waiting. Triggers:

- A turn hits the hard cap: the provider rejected the request, or the token
  count is over 90% of the budget.
- The user hits "Compact now". The fast tier is the default; the user can
  still wait for a quality compaction.

Fast tier rules:

- **Single model call, minimum effort.** Reasoning disabled. No deliberation.
- **One shot.** Same template as the quality tier, plus an instruction to be
  terse and preserve every ANCHOR and every OPEN thread. The target is a floor
  on safety, not a goal.
- **Cut from the middle-out, not the tail.** Oldest turns go first; the
  recency window is untouched, exactly as in Path A.
- **Never summarize the live question.** The turn the user is mid-way through
  stays in the message list, so compaction never breaks the train of thought.

The task model (formerly the compaction model) is a per-provider setting, not
hardcoded. It is stored as `provider_settings.task_model`
(`migrations/0007_add_provider_compaction.sql`), loaded by
`src/core/handlers/instance_settings.rs::load_task_model`. `NULL` means
the conversation's own model is used. Besides compaction it runs the other
background tasks: chat titles and instruction gathering.

## Key moments → memory

A compaction is lossy by design, so the compaction model also emits a
`key_moments` array alongside the summary:

```json
[
   { "kind": "decision", "text": "chose Vue for the frontend because..." },
   {
      "kind": "constraint",
      "text": "no external CDNs, everything is self-hosted"
   },
   {
      "kind": "preference",
      "text": "user wants inline tool calls, shown as text"
   },
   {
      "kind": "artifact",
      "text": "added src/core/rate_limit.rs — the rate limiter"
   },
   {
      "kind": "open",
      "text": "the user hasn't confirmed whether this plan is good"
   }
]
```

Rules:

- At most 8 moments per compaction; more than that and the flags stop being
  signals.
- Each moment carries a `message_ref` (the `ChatMessageId` it came from), so
  it can be traced back to verbatim text and re-expanded on demand.
- Kinds are a closed enum: `decision`, `constraint`, `preference`, `artifact`,
  `open`. A new kind invalidates stored moments.

These flags are the bridge to the planned long-term memory feature.
Promotion policy:

- Moments _referenced by later user turns_ ("remember when we decided…") rank
  highest: the user is still acting on them.
- Moments attached to an artifact (a file, a decision, a known bug) rank above
  moments attached to a feeling or context, because the former are
  reconstructible.
- Moments from a _stale and unfinished_ conversation (Path A's input) are the
  first promotion candidates: that is where detail gets dropped silently.

Storage is a future `conversation_moments` table (`conversation_id`,
`message_id`, `kind`, `text`, `created_at`), filled by the same model call
that writes the summary. Until then, moments live only inside the summary text
and are re-derived on every compaction.

## What the model and the user see after compaction

Compaction changes two views (what the model sees and what the user sees)
and only those two. The database never changes.

### The model

A compaction produces a `compaction` record per conversation: the summary, the
`key_moments` JSON, the tokens saved, and the model and prompt that produced
it. It is never a message and never sent to the provider directly. Before any
turn, the handler calls `get_compacted_history`:

- summary + key moments become a fixed `system` message at the top, standing
  in for everything before the recency window;
- the recency window follows as plain `user`/`assistant` messages, verbatim.

The provider therefore always sees: system prompt, summary system message,
live tail. The summary is anchored at the top and the tail is appended, so
cached prefixes stay valid across turns.

The raw history stays recoverable: `GET /api/v1/conversations/:id/messages`
returns the full, un-compacted list.

### The user

The user never sees the summary message, the token counts, or any
"COMPACTED CONTEXT" marker; that is internal. What they see:

- the conversation history, un-compacted, as before;
- when a compaction happens mid-chat, a single assistant-style line
  acknowledging it (_"Context compacted — the conversation is now under the
  token budget; I remember the decisions above."_);
- on the hard cap, an explicit notice before their next turn that the chat
  needs compaction, with a "Compact now" button that runs Path B
  immediately.

### Transform mechanics

- Both paths run the same transformation and the same system-injection code
  path; the tier only changes the prompt, never the shape of the output.
- A compaction keeps the chat running: it does not terminate or restart the
  conversation, it transforms the window and the conversation continues.

### Cross-model compaction

Duplicate prompts within a conversation mean any model can in principle
continue it. Cross-model context restoration should be tested. Compaction is
therefore not model-specific: it produces `system` and `user` messages any
provider's model can reason over, with nothing provider-specific in the
flagging or the summary.

## Re-expansion: the `search_messages` tool

Compaction is lossy on purpose; retrieval makes the loss affordable. The raw
history is never deleted (`messages` keeps every message), so anything
summarized away stays recoverable: the model just has to ask for it.

So the model gets one extra tool, `search_messages`:

- **In the base system prompt** of _every_ conversation, including compacted
  ones, so the model always knows it exists. Tool definitions and the
  system prompt are themselves subject to the overhead line in the budget.
- **Takes a query string.** Searches `messages.content` with trigram matching
  plus camelCase splitting (`"rateLimitService"` → `rate limit service`,
  `rate_limit`, `rate`), case-insensitive, over user messages only:
  the assistant's own earlier summaries don't match the search,
  they _are_ the summary.
- **Returns up to 25 matches**, each with message id and created at,
  snippet-limited and capped by tokens.
- **Defined and executed in the same handler** as the other conversation
  tools (`chat_tools.rs`), scoped by `user_id` + `conversation_id` so one
  user's chat never leaks into another.

On results:

- A result carries a `message_ref` handle: the message id and a conversation
  id. The model can re-read full messages by reference (`read_message`) or
  place a **system message** with the reference, so its view of a
  compacted thread starts enriched.

**Cross-session is the same pattern over all chats.** `search_messages` is
scoped to one conversation (`user_id` + `conversation_id`), which is the
case that matters: a compacted chat stays fully searchable from the summary
plus retrieval, so nothing is truly lost. The summary is a pointer back,
not just a replacement. Searching across _all_ of the user's conversations
is covered in [cross-chat-search.md](cross-chat-search.md).

## Cost controls, summarized

- Under the soft cap: **do nothing**. The cheapest token is the one never
  sent.
- Idle over the soft cap: **background compaction**, quality tier, full
  template, `key_moments` emitted.
- Active at the hard cap: **fast tier**, single call, minimum effort, terse.
- Never compact what is still load-bearing: the recency window and the live
  question pass through untouched on both paths.
- Never re-send reasoning; never inline attachments; truncate tool results to
  head + tail (512 tokens each) before they enter the summary prompt.

## Implementation pointers

- Message and conversation shapes: `src/core/models/chat.rs`
  (`Conversation`, `Message`, `MessageAttachment`); compaction rows:
  `src/core/models/compaction.rs` (table `conversation_compactions`,
  migration 0015).
- Compaction model selection: `src/core/handlers/instance_settings.rs::
  resolve_task_model`, backed by `provider_settings.task_model` per
  provider; the account's `UserSettings.local_tasks` toggle forces the local
  provider's task model.
- Context windows: `ProviderSettings.context_windows` in the instance settings
  blob, filled by the admin model picker (live listing, or by hand for local
  models that publish none). `instance_settings::load_context_window` is the
  only source for `compaction::context_window`: no provider lookup, and a
  model without a saved window is skipped (compaction disabled).
- Background path (A) lives in `src/core/handlers/compaction.rs`: the
  scheduler job (`tick`, spawned by the multi-job runner
  `src/core/handlers/tasks.rs` from `HandleServer::run`), `compact_conversation`,
  and `get_compacted_history` (wired into `send_message`'s history build).
  The per-user "allow automatic background compacting" toggle is
  `UserSettings.background_compaction` (default off), read each tick via
  `user_settings::background_compaction`.
- Eligibility is resume-gated: only conversations the user has come back
  to at least `MIN_RETURNS` times are compacted. A return is a send
  arriving after the idle threshold, counted by `note_return` at the top
  of `send_message` (before the message insert touches `updated_at`) into
  `conversations.returns`; the candidates query filters on it. A one-off
  long session is never compacted — its durable content belongs to the
  memory flow instead. For those sessions the manual path exists:
- **Manual "compact now"** (`compact_now`, owned via
  `chat::load_owned_conversation`, route
  `POST /api/v1/conversations/{id}/compact`). It skips the scheduler's
  eligibility gates — idle, `MIN_RETURNS`, the soft cap and the owner's
  `background_compaction` toggle are not consulted — but keeps the
  correctness checks: nothing-new returns the stored row without a model
  call (idempotent button), a saved context window is required (error,
  not skip), and a conversation whose everything fits the recency window
  has nothing to compact.
- **Local tasks** (the account setting `UserSettings.local_tasks`, toggled in
  the settings page's Tasks section): when on, every task-model run —
  background compaction, manual "compact now", title generation and
  instruction gather — resolves to the local provider and its configured
  task model (`instance_settings::resolve_task_model`, called at each model
  selection). There is deliberately no fallback to a paid provider: an
  unconfigured local provider fails the run with an error instead of
  silently spending money. The settings UI shows the toggle only when the
  admin has allowed a local model (the local provider enabled with a task
  model picked). Off (the default) changes nothing.
- **The status list** (`GET /api/v1/compactions` → `CompactionRun`): the
  account's most recent runs — conversation title, time, tokens before →
  after — shown in the settings' compaction section, so the user can see
  whether background compaction has run at all. Minimal rate tier; the
  summary text itself never leaves the server here.
- **The button is status-driven** (`GET /api/v1/conversations/{id}/compaction`
  → `CompactionStatus`): the estimate is of what the next turn would
  actually send — full history without a row, summary + tail after
  `covered_through` with one — because the raw message estimate never
  drops. Like other tools, the comparison runs against the model's full
  context window, not the budget: `suggested` is
  `estimated >= COMPACT_BUTTON_RATIO × window`
  (`COMPACT_BUTTON_RATIO = 0.80`); the donut and tooltip in the chat show
  the same window share. `context_window` is `None` without a saved
  context window and never suggests.
- Prompts (titles, compaction): `src/core/prompts.rs`.
- Provider-facing message shape: `services/providers::ChatMessage`.
- Conversation tools (and where `search_messages` would register):
  `src/core/handlers/chat_tools.rs::registered_tools` /
  `execute_tool`; message rows via `schemas::MESSAGES_LIST_BY_CONVERSATION`.
- Schema changes go through a new numbered file in `migrations/`
  (the next free number is 0018).

## Follow-ups (not built yet)

- **Chat-side compaction notice with token numbers.** Compaction is
  invisible today: the summary goes to the provider only; the chat shows
  nothing. `tokens_before` / `tokens_after` are stored on the row but no
  route exposes compaction info to the chat UI. Show a subtle system-style
  line in the conversation ("older messages summarized — context ~12.4k →
  ~3.1k tokens"), fed by the latest compaction row; the boundary clamping
  (`covered_through`) already guarantees nothing is sent twice.
- **Fast-tier active compaction (hard cap).** The strategy table names an
  "active at the hard cap" tier (fast, single call, terse). Only the
  background path exists.
