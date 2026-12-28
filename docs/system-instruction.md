# Personalisation

How the user shapes every chat with a personal instruction, and how the
"gather preferences" flow revises it from their memory files, line by line.
Read this before touching the personalisation section, the memory file
store or the system prompt injection.

## What it is

The account settings document (`user_kv`, key `settings`) carries an
additive `system_instruction` field; see
[compaction.md](compaction.md) for the same document pattern on the
instance side. When set, every chat run injects it after the workspace base
prompt at send time (`src/core/handlers/chat/conversations.rs`, the `messages.insert(0,
ChatMessage::system(...))` in `send_message`):

```
The workspace is your private workbench; …

## User instruction

<the user's instruction>
```

It is never stored as a message row: history stays user/assistant only, and
changing the instruction applies to new sends immediately, not to old
conversations' stored text. None or blank means the base prompt alone.

The editor lives in the settings modal (Personalisation section,
`InstructionsSection.vue`). The user types preferences straight into the
instruction and saves with the Save button (`PUT /user/settings`, same
full-replace as the rest of the document).

## Memories

The account's durable knowledge lives as markdown files, not in this
document; see [memories.md](memories.md). The chat injects them after the
user instruction (`## User memories`) and the gather flow reads the same
tree.

## Gather preferences

The button in the personalisation editor runs one round trip:

1. **Save**: the draft is stored first, so the diff is against what is on
   screen (`PUT /user/settings`).
2. **Gather**: `POST /user/instruction/gather` loads the stored instruction
   plus the account's memory files and asks the model to produce a revised
   instruction (`prompts::INSTRUCTION_GATHER`). Model choice mirrors title
   generation: the user's default provider, its compacting model when
   configured, else the default model itself; no default anywhere reads as
   an error.
3. **Diff**: the backend computes a line diff between the stored
   instruction and the proposal (`src/core/handlers/chat/diff.rs`, hand-rolled LCS) and
   returns review rows (`same` / `added` / `removed` / `changed`), not raw
   text. One implementation, deterministic rows.
4. **Review**: the client renders `LineDiff.vue`: every changed row gets
   accept/reject toggles and defaults to rejected, so untouched lines keep
   the stored text.
5. **Apply**: `POST /user/instruction/apply` takes the composed
   instruction, stores it in the settings document and returns the whole
   document, keeping every device in sync without a second read. Line
   decisions are not recorded; the memory files are the learning input.

A blank composed instruction clears it: rejecting everything lands back on
the stored text (which apply then rewrites unchanged), accepting a proposal
that removed every line clears the field.

## Policy notes

- Rate limits live in the web layer rule table: gather is `High` (one full
  LLM round trip per click), apply and memory writes/deletes are `Medium`.
- The instruction is bounded server-side (8000 chars) and the memory block
  is bounded by the tree's own write-time cap (see
  [memories.md](memories.md)), so a client cannot push unbounded payloads
  through the flow.

## Per-project instructions

The account instruction always applies. Chats filed in a project with a
non-empty project instruction additionally get that instruction under
`## Project instruction`, in the project block after the account-level
`## User instruction` and `## User memories`. Project chats and their shared
folder are described in [projects.md](projects.md).
