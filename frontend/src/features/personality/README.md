# personality feature

The account's personalisation: the global system instruction every chat runs
on, and the memory files the chat agent writes. Backend:
`src/services/web/handlers/instruction.rs` (gather/apply) and
`src/services/web/handlers/memories.rs` (memory files).

## The personal instruction

`components/InstructionsSection.vue`: the instruction is a field of the
account settings document (`system_instruction`, via
`features/settings/api/userSettings.ts`). The gather flow
(`POST /user/instruction/gather`) asks the model to revise the instruction
from the account's memory files; the reply comes back as a line diff
(`shared/components/LineDiff.vue`) and apply composes the accepted lines into
the stored instruction.

## Memory files

`components/MemorySection.vue` + `api/memories.ts`: a markdown tree the chat
agent writes (the `save_memory` tool) and the account edits here. Import maps
picked markdown files into the tree's taxonomy (people/projects/topics/areas)
and reports skips; export downloads the tree as a zip. Delete moves a file to
the server-side trash and offers an undo toast; restore never replaces a live
file. Memories are only written by the agent and imports — no hand authoring.

The memory browser's list and edit views teleport into the settings modal's
`#settings-layer` takeover (the modal lives in `features/settings/`), so they
cover the whole panel instead of appearing inline.

## Cross-feature dependencies

- personality → settings: the account settings document's type and writers
  (`features/settings/api/userSettings.ts`).
- Rendered inside the settings modal (`features/settings/`), which imports
  `components/PersonalisationSection.vue` as a nav section.
