# artifacts feature

Artifacts are working items (v1: designs) with a real folder of files under
`{data_dir}/{user_id}/artifacts/{id}`. Backend: `src/services/web/handlers/artifact.rs`
and `src/core/handlers/artifact/artifacts.rs`.

## Library page (T8)

Designs live on their own page, `/artifacts` (`pages/ArtifactsPage.vue`), reached
from the sidebar's "Your artifacts" nav entry under "New". The sidebar's
chats-and-tasks list shows only chats; a chat with `artifact_id` gets the
artifact mark instead of the dot.

- Cards come from `GET /artifacts` (`latest_conversation_id` included). The
  thumbnail is the preview route (`/api/v1/artifacts/{id}/preview/index.html`)
  in a sandboxed iframe (no `allow-same-origin`), scaled down and click-through.
- Clicking a card opens the latest linked chat, or starts one when none is
  linked. The card menu has "New chat" (always a fresh linked chat), rename
  (inline PATCH), and delete (confirmed; unlinks chats, chats remain).
- "New design" creates the artifact (`POST /artifacts`) then its first linked
  conversation (`POST /conversations` with `artifact_id`). The two calls are
  separate, so the conversation half can fail on its own: the card stays, an
  inline error offers retry, and clicking the card retries too.
- Cross-feature chat opening goes through `shared/composables/useArtifactChat.ts`
  so this feature never imports the chat feature.
- All strings live under `artifacts.*` in `en`/`nl`/`id`.
