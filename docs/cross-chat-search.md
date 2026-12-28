# Cross-chat search

How the model finds things outside the conversation it is in. Read this
before touching search tooling. `search_messages` inside one conversation is
covered in [compaction.md](compaction.md); this doc covers searching across
all of the user's conversations.

## Two notes so far

### 1. Search on title, take the last response as the description

The chat list the model sees (and the index it can search) is built from
each conversation's `title` plus its **last assistant response**, used as a
small description:

- `conversations.title` when set, else generated from the first message with
  the compacting model (the title path in `src/core/handlers/chat/conversations.rs`).
- The description is the tail of the most recent assistant message,
  truncated to a fixed cap (a few hundred tokens is plenty; it is a label,
  not a summary). No extra model call: both pieces are already stored, so
  indexing costs nothing.
- When a conversation is compacted, the compaction summary replaces nothing
  here: the last assistant response in the table is still the description.
  A compacted chat stays findable by what it last said, not only by its
  summary.

### 2. A dedicated tool prompt so tools are not overused

Search is powerful and therefore expensive in context and latency, so the
tool gets its own prompt section in the system prompt with hard rules on
**when not to use it**:

- **Only when the user asks for it, or when it is really needed** to answer
  the current question; earlier turns of this conversation, or facts the
  summary already carries, are preferred.
- Never search "to get oriented" in a chat whose summary is already in
  context; re-read by `message_ref` first, search only when the answer is
  genuinely not there.
- At most one search per turn unless the user pushes back on the results.
- The tool prompt states the cost plainly: every call adds tokens and a
  round trip, and an unnecessary search is a worse answer than no search.

The prompt lives in `src/core/prompts.rs` next to `TITLE`, and the tool
registration follows the existing pattern in
`src/core/handlers/chat/chat_tools.rs` (`registered_tools` / `execute_tool`),
scoped by `user_id` so one user's chats never leak into another.

## Open

- Whether search extends to attached files (images, PDFs) or message content
  only.
- Ranking: recency vs. relevance mixing for many matches.

## Ranking note (groups and projects)

`CONVERSATIONS_SEARCH_BY_USER` now boosts chats in the current chat's filing
before recency: artifact match, then same project, then same group, then
`updated_at DESC`. The boost only matters at the `CHAT_SEARCH_MAX_RESULTS`
cut-off (8 results): with more matches, a relevant older same-project chat
otherwise falls out of the list. See [projects.md](projects.md).