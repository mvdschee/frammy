# chat feature

The chat surface: hero (no conversation) → thread, the streaming client, and
message rendering. Backend: `src/services/web/handlers/chat.rs` (conversations,
messages, SSE) and `src/core/handlers/chat/attachments.rs` (uploads).

## State: `useChat` is the whole model

`composables/useChat.ts` keeps module-level refs (conversations, activeId,
messages, stream, error) so the sidebar and ChatPage work on the same
instance — the `useSettings` pattern. ChatPage is view-only on top of it.

## The send pipeline

`send()` is one sequence, each step chosen deliberately:

1. Optimistic user bubble is appended (local id) so the UI never waits.
2. Pending attachments upload first; on failure they stay pending for retry
   and the send aborts. On success their ids go onto the optimistic bubble,
   so images render through the normal cached path while the reply streams.
3. `sendMessageStream` POSTs and parses SSE by hand (EventSource cannot
   POST). Events: `delta`, `reasoning`, `tool_delta`, `done`, `tool_done`,
   `error`, `title`.
4. After the stream, `drained()` waits for the typewriter to finish, then a
   refetch replaces the live bubbles with persisted history — the server
   persists as it goes, so GET is the source of truth. A refetch of the list
   picks up server-generated titles (a `title` event also updates the
   sidebar live).

## Rounds and the typewriter

A reply is `StreamRound[]`: reasoning, tool calls, text, in the order they
streamed. `done` closes a round — also for a tool round, before its tools run
— and text/tool activity after it opens the next (a late `title` does not).
`tool_done` marks a call's tool finished in that round, so live state and the
studio preview update mid-turn. Providers often deliver everything in one or two
deltas, so deltas queue into a typewriter budget (90–360 frames, ~1.5–6 s)
and drain on rAF; `flushPending()` dumps the queue on error paths and
navigation.

## Attachments

Any file, ≤ 25 MB, ≤ 4 per message — the client mirrors
`src/core/handlers/chat/attachments.rs`; changing one means checking the
other. Images are preprocessed and sent to the model as image parts; other
files keep their upload name, append as file chips in the composer and
message bubble, and reach the model as text (valid UTF-8, capped) or a
metadata line (binary). Only the current message's images are inlined, within
a 5 MB per-image / 10 MB aggregate budget; older attachments become bounded
metadata references. Retrieved web, chat and tool content reaches the model
inside escaped `<untrusted_data>` blocks. Drag and drop anywhere on the chat page attaches the
dropped files and lights up the composer's drop overlay.
Workspace files the model creates are shared into the chat by the
`share_file` tool (`core/handlers/chat_tools.rs`), whose void result the
model never echoes; `FileCard.vue` renders each card from the tool call
(path + conversation), images inline with a download button, anything else
click-to-download via `GET /conversations/{id}/files/{path}`.
Upload is multipart via plain fetch (the JSON content-type `request` forces
would break the boundary). Rendered images fetch through
`lib/attachments.ts`, a bounded object-URL cache (last ~20) so re-renders
don't re-download. The lightbox (`lib/lightbox.ts` + `Lightbox.vue`) is one
shared fullscreen viewer with download; filenames derive from the blob type.

## Markdown

`lib/markdown.ts` renders assistant content: marked → highlight.js (core
build, languages registered explicitly) → DOMPurify. Keep sanitization last;
never render raw provider output.

## Design references

Picking an element in select mode stores one pending reference in `useChat`
(`pendingDesignRef`: artifact file, CSS selector, short text snippet). The
composer shows it as a chip ("Selected element in <page>", the page's file
name without its extension) and focuses the textarea; sending with empty text
is allowed. `lib/designRef.ts` owns the format: the reference rides at the top
of the user message as one `[design-ref] <json>` line (`composeDesignRef`),
which the model reads as the exact file and element, and the bubble renders as
that chip (`splitDesignRef`, falling back to plain text on any invalid line).
The pending reference clears on send, on switching or creating a chat, and on
logout; the design prompt tells the model to edit that element in that file.

## Studio preview

`ArtifactPreview.vue` is the live preview half of the studio: one sandboxed
iframe (no `allow-same-origin`, like the library thumbnails) pointed at
`index.html`, or at the reserved `__studio.html` path for a `design_system`
artifact, where the backend renders all manifest cards into one stitched page
with its own section nav. A design with a usable `canvas.json` instead loads
its canvas document from the reserved `__canvas.json` path and renders
`DesignCanvas.vue`: artboards from the canvas laid out at their x/y/w/h on a
pannable/zoomable stage, each a live page in its own sandboxed iframe at the
same preview-token base URL, with annotations as text notes on the stage, the
pages in a compact popout menu over the stage on every screen size, and a
select/pan/zoom/fit toolbar. Select is the normal tool: panning is the hand
toggle, and while the hand is off the canvas is in select mode, which tells
every artboard frame to pick elements (hover draws a 1px accent outline in the
app DOM from the frame's rect; clicking emits a reference instead of
activating the element). The single-page design preview is in select mode too;
design systems (the stitched studio page) do not support picking. Canvas frames
opt into the preview route's bridge (`?canvas=1`), so trackpad zoom over an
artboard zooms the canvas instead of the browser page. A design without
`canvas.json` (404 from `__canvas.json`) keeps the single `index.html` frame;
a failed metadata fetch keeps the current view. It reloads (cache-busted,
300 ms debounce) when a finished file-mutating tool call (`write_file`,
`edit_file`, `bash`) changes the files mid-turn, when a turn ends with changes
since the last load, when the tab is returned to, or on the reload button;
mid-turn reloads wait for a 20 s grace after the previous load so tool bursts
stay under the preview asset rate limit, while the end-of-turn reload always
fires; persisted calls count only when no live round still lists their id, so
a mid-run refresh cannot count an in-flight call before its tool finishes.
Switching between
the chat and preview views keeps the loaded frames alive and a plain text
reply leaves the preview alone. The canvas re-fetches the layout with the same
token and keeps the camera when the artboard layout is unchanged. A reload or
remount restores where the user left off: the single preview frame reports its
scroll offset through the bridge (`?scroll=1`) and gets it restored on its
next load, and the canvas stores its camera (center + zoom + active page) per
artifact in `sessionStorage`, keyed to the layout so a layout change falls
back to a fit. Mint, load and revoke are serialized so a hide/switch never
races a late mint; leaving the tab or unmounting revokes the token and clears
the canvas and frame.

## Model switching

`ModelPicker` (`shared/components/`) changes the model/effort of a
conversation between messages (`updateConversation` PATCH; `effort: null`
clears to the provider default — the "double option" in `api/chat.ts`). On
the hero it holds a per-chat draft pick: the next conversation starts on it
and the draft clears once that chat exists — it never changes the account
default (Settings > General and `features/settings/api/userSettings.ts`
own that).
