# Memories

How the account's memories work: a markdown file tree on disk the chat agent
writes and the account edits. Read this before touching the memories
handlers, the memory tools or the prompt injection.

## What it is

Memories are the assistant's durable knowledge about the account: people,
projects, topics, preferences. They live as plain markdown files, not in the
database. They are authored content, so they read and edit like any other
note:

```
{data_dir}/{user_id}/memories/
  profile.md
  people/jane.md     ← frontmatter + [[sam]] wiki links
  projects/app.md
  topics/cooking.md
  areas/
```

File format: standard markdown with YAML frontmatter carrying `name` and
`description`, and `[[name]]` wiki-links between memories:

```markdown
---
name: "jane"
description: "Jane — a colleague the user works with daily"
---

- Jane is a colleague ([[sam]] manages the team they are both on)
```

The folders are conventions the agent follows (`profile.md`, `people/`,
`projects/`, `topics/`, `areas/`), not a schema. Any `.md` path up to four
levels deep is accepted. No frontmatter is parsed server-side; files are
stored and returned verbatim.

## Who writes them

Both sides:

- **The agent**, during chats, through the `save_memory` tool
  (`src/core/handlers/chat_tools.rs`): args `path` + `content`, confined to
  the memory root like every other path tool. The tool description states
  the format and tells the agent to update or correct an existing memory
  instead of duplicating it.
- **The account**, in the settings modal's Personalisation section
  (`PersonalisationSection.vue` → `InstructionsSection.vue` +
  `MemorySection.vue`): the Memory area navigates one level deeper from the
  settings rows: the list view shows the tree grouped by folder, clicking a
  file opens the editor view. Files can be edited or deleted here, but not
  hand-created: they are written by the agent or by imports. The backend
  routes:

  - `GET /user/memories` — all files with content, one fetch.
  - `PUT /user/memories/{*path}` — create or update.
  - `DELETE /user/memories/{*path}` — delete (empty parent directories are
    pruned).
  - `POST /user/memories/import` — bulk import (rate limit `Medium`).
  - `GET /user/memories/export` — the tree as a zip download (rate limit
    `Minimal`).

Core logic is in `src/core/handlers/memories.rs`, shared by the HTTP layer,
the gather flow and the chat prompt.

## Where they surface

- **Every chat**: only `profile.md` in full (capped at 4 KiB), plus a one
  line index of every memory (`path: description` from the frontmatter)
  under `## User memories`. The agent pulls anything else in full through
  the `read_memory` tool when the conversation touches it, and keeps
  memories correct through `save_memory`. Files on disk under the data
  dir, 0600 permissions, only the owning account's tree is ever touched
  (`safe_path` confinement, symlinks skipped). A missing `profile.md` is
  fine: index-only prompt.
- **Gather preferences**: the gather call sends the whole tree to the
  compacting model (`### path` sections, frontmatter stripped, no cap) so
  the proposed instruction reflects everything the memories say. Gather
  needs all of it: the rules live in the files and there is no signal for
  which ones are current. The tree is bounded at write time (256 KiB), so
  the block cannot exceed it; one-shot, no tools.

## Background extraction (Path C)

The task model can also write memories without anyone asking: the daily
background job (`src/core/handlers/memory_extract.rs`, registered in
`tasks.rs` as `memory_extraction`) reads each account's new chat messages and
folds the lasting, non-sensitive parts into the tree. Off by default
(`background_memories` on the user settings, opt-in like background
compaction — it sends conversation content to a model).

- **Source: raw messages, never compaction summaries.** Summaries are
  deliberately lossy and skip the recent tail; inheriting their gaps would
  bake them into memory permanently.
- **Cursor**: the `memory_progress` table (migration 0018) holds one row per
  conversation — the last message id folded into the tree plus its
  `created_at`. Messages load from the cursor's `created_at` inclusive and
  the runner skips up to and including the cursor id, so duplicate
  timestamps cannot skip or replay a message. The cursor advances only
  after a successful run, so a failure retries tomorrow over the same
  window.
- **Cadence**: one scheduler tick per day. A run is due when the last
  attempt is ≥24h old (skip the failed day) and the last success is older
  than the cadence — daily for the local provider, every 3 days for a paid
  one (`memory_runs` table: last attempt, last success, last error).
- **Bounds**: 6 conversations per run (oldest activity first), 60 messages
  per conversation (a conversation with no cursor starts at the tail only),
  10 `save_memory` / `delete_memory` calls per run, shared by all its
  conversations.
- **One model conversation per conversation**, oldest first, each starting
  from the memory files as they are at that moment, so later ones build on
  what earlier ones wrote. A conversation that fails is logged and keeps
  its cursor for the next run while the rest go on; the run then counts as
  failed so the skipped ones are retried on the next due day.
- **Privacy is prompt-level** (`prompts::MEMORY_EXTRACT`): skip secrets,
  credentials, very private/personal details, and anything that would not
  be useful later; when in doubt, leave it out. The same stance as the
  `save_memory` tool. There is no code-level PII scan.
- **Tools**: the run offers the model the three memory tools and nothing
  else (`chat_tools::memory_tools`: `read_memory`, `save_memory`,
  `delete_memory`) — the same definitions and validated write path as the
  chat agent. The prompt carries the profile and the index; the model reads
  a file in full before changing it and edits through the tools, in rounds,
  until it replies without a tool call. Every other background task
  (compaction, titles, instruction gathering, model verification) sends an
  empty tool list. One failed tool call is reported back to the model, not
  fatal.
- **Usage**: the run's tokens and cost land in the `usage_events` ledger
  tagged `memories` (see docs/usage-accounting.md).
- **Status**: `GET /user/memories/runs` (rate limit `Minimal`) returns the
  last attempt/success/error; the settings Tasks section shows it as one
  line under the toggle.
- **Concurrency**: one pass at a time per process (`RUN_LOCK` in
  `memory_extract.rs`). A pass walks accounts sequentially, awaiting each
  user's run before the next; inside a user, conversations run one after the
  other. The daily tick and an admin trigger serialize on the same lock, so
  two passes never overlap (a scheduled tick waits for a manual pass in
  flight).
- **Admin trigger**: `POST /api/v1/admin/memories/run` (rate limit `Medium`)
  starts a manual pass over every account on its own task and returns 202;
  409 while a pass is running. It skips the due cadence for all accounts and
  ignores the `background_memories` toggle only on the triggering admin's
  own account — other accounts keep their opt-in. `GET
  /api/v1/admin/memories/runs` (rate limit `Minimal`) returns `{ running,
  accounts }` with every account's email and run bookkeeping; the admin
  tab's Background memories section triggers and polls it while running.

## Import and export

The settings UI's Memory area has an **Import memory** row (bring memories
over from another AI provider) and an **Export memory** row (zip download).
No other assistant is ever named in the copy.

**Import**: the browser picks a folder (`webkitdirectory`); the client sends
only `.md` files, sent as `{ files: [{ path, content }] }` to
`POST /user/memories/import`. The client strips the picked folder's name
from `webkitRelativePath` (unless the folder is itself a taxonomy folder),
filters oversized files against the per-file cap, and forwards the server's
skips. The server (`import_memory_files`) maps each path into the taxonomy:

- `profile.md` (any case) stays `profile.md`.
- A first segment matching `people/`, `projects/`, `topics/` or `areas/` is
  kept (lowercased); the rest of the path is preserved.
- Anything else lands under `topics/<original path>`.

Each file is skipped (reported, not fatal) when the mapped path would not
validate (non-`.md`, dot segment, depth > 4) or breaks a cap. The batch
aborts only on filesystem errors. Overwrites of existing paths are allowed
(re-importing is idempotent); caps are checked against one snapshot of the
tree plus what the batch already wrote, with overwrites charged their full
size, a conservative byte check. Every write, single file or import, goes
through `filesystem::write_file_under`: the path is validated, normalized
and confined to the memories root via `safe_path`, and parent directories
are created there.

**Export**: `GET /user/memories/export` returns
`application/zip` (`memories.zip`) with one deflate entry per memory file,
relative path as name, no directory entries. Built by `export_memory_zip`
(the `zip` crate, deflate feature only); an empty tree yields a valid empty
archive.

## Caps

Per file 64 KiB; the tree as a whole 200 files / 256 KiB; the always-on
prompt block 4 KiB of profile. `.md`
extension only, no dot files, depth ≤ 4. Rate limit for the write routes:
`Medium`. The gather block is uncapped (the tree bound is the cap).

## Open

- Relevance ranking for the index (today: sorted by path) if the tree
  grows past a pageful.
- The old accept/reject feedback loop from the gather review was dropped in
  the rework; if it returns, it should write to this tree rather than the
  former `memories` table.
