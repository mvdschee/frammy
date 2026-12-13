# Memories

How the account's memories work: a markdown file tree on disk the chat agent
writes and the account edits. Read this before touching the memories
handlers, the memory tools or the prompt injection.

## What it is

Memories are the assistant's durable knowledge about the account: people,
projects, topics, preferences. They live as plain markdown files, not in the
database — they are authored content, so they read and edit like any other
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
`projects/`, `topics/`, `areas/`), not a schema — any `.md` path up to four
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
  settings rows — the list view shows the tree grouped by folder, clicking a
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
  line index of every memory — `path — description` from the frontmatter —
  under `## User memories`. The agent pulls anything else in full through
  the `read_memory` tool when the conversation touches it, and keeps
  memories correct through `save_memory`. Files on disk under the data
  dir, 0600 permissions, only the owning account's tree is ever touched
  (`safe_path` confinement, symlinks skipped). A missing `profile.md` is
  fine: index-only prompt.
- **Gather preferences**: the gather call sends the full tree to the
  compacting model (`### path` sections, capped at 32 KiB) so the proposed
  instruction reflects everything the memories say. It is a one-off per
  click, so the full content is affordable there.

## Import and export

The settings UI's Memory area has an **Import memory** row (bring memories
over from another AI provider) and an **Export memory** row (zip download).
No other assistant is ever named in the copy.

**Import**: the browser picks a folder (`webkitdirectory`); the client sends
only `.md` files as `POST /user/memories/import` —
`{ files: [{ path, content }] }`. The client strips the picked folder's name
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
size — a conservative byte check. Every write — single file or import — goes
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
prompt block 4 KiB of profile; gather's full-tree block 32 KiB. `.md`
extension only, no dot files, depth ≤ 4. Rate limit for the write routes:
`Medium`.

## Open

- Relevance ranking for the index (today: sorted by path) if the tree
  grows past a pageful.
- The old accept/reject feedback loop from the gather review was dropped in
  the rework; if it returns, it should write to this tree rather than the
  former `memories` table.
