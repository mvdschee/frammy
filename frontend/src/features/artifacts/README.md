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
  thumbnail is a stored screenshot served as a plain cookie-authenticated
  image: `/api/v1/artifacts/{id}/thumbnail` via the shared
  `components/ArtifactThumbnail.vue` (`<img loading="lazy">`, no token, no
  iframe). The server keeps one `.thumbnail.png` (a reserved hidden file) in
  the artifact folder and captures `index.html` at 960×600 under the preview
  CSP when the file is missing or older than the newest non-hidden source
  file; otherwise it serves the stored PNG straight from disk without starting
  a browser. Response caching is half a day (`Cache-Control: private,
  max-age=43200`) because the card is an identifying preview, not an accuracy
  display. A missing page, browser or sandbox returns 404 and the card keeps
  its `artifacts.previewEmpty` placeholder.
- The preview route
  (`/api/v1/artifacts/{id}/preview/{token}/...`) is still used by the studio
  live preview, unchanged, and is authenticated by a short-lived token in the
  URL path, minted by `POST /artifacts/{id}/preview-token` (ownership-checked,
  2 min, bound to the artifact id). The token segment precedes the file tree
  so relative assets inherit it. A cookie does not work reliably here: the
  opaque sandbox makes asset requests cross-site, and Firefox omits even
  `SameSite=None` cookies from those subresources. Mint a token before probing
  or loading the studio iframe; artifact JS can read it, so the scope stays
  read-only and short-lived.
- Only one preview token is live per artifact (`jti` checked against the
  in-memory cache): a fresh mint invalidates the previous token, and
  `DELETE /artifacts/{id}/preview-token` revokes it immediately. The studio
  preview revokes on tab background/unmount and re-mints when shown again, so
  a copied URL stops working once the preview is no longer on screen; hiding
  the panel behind a view switch keeps the loaded frames alive instead of
  reloading them.
- `__studio.html` is a reserved preview path served by the route
  (`core/handlers/artifact/studio.rs`), never a file in the artifact folder.
  For a design system it stitches the `manifest.json` cards into one page —
  cards grouped by `group` (groups in first-appearance order, manifest order
  within a group) with the side nav following the same order, one section per
  card, stylesheet links and scripts emitted once, each card's `<style>`
  scoped to its section — and
  falls back to `index.html` when there is no usable manifest. The studio
  panel loads it in a single iframe so the preview route serves one document
  instead of one frame per card (each frame refetched the shared assets and
  tripped the asset rate limit); the library thumbnail captures `index.html`.
- `__canvas.json` is the other reserved preview path
  (`core/handlers/artifact/canvas.rs`), never a file in the artifact folder.
  It parses a design's optional `canvas.json` (artboards with `file`, `x`,
  `y`, `w`, `h`, `title`; text annotations; `$preview` as the default
  artboard size when `w`/`h` are missing) with hard bounds, keeps only
  artboards whose file exists, and serves the result as JSON. Missing or
  unusable canvas reads as 404, so the studio keeps the single `index.html`
  preview. The studio's canvas view renders the artboards as sandboxed
  iframes in the app origin (a preview document is opaque-origin and could
  not frame the artboards under the preview CSP), and the canvas frames
  reuse the same preview token as every other page. The preview route injects
  a small bridge script into HTML files only when the query carries
  `canvas=1` (artboard frames: wheel/gesture relay, so trackpad zoom over an
  artboard zooms the canvas instead of the browser page) or `scroll=1` (the
  single preview frame: scroll offset relay and restore after a reload). Both
  flags also carry select-mode picking: `frammy:pick-mode` tells the page
  whether picking is active; while active it swallows pointer/click/submit
  events so links, buttons and forms do not activate; it posts
  `frammy:pick-hover` with the hovered element's client rect (or null) and
  `frammy:pick-select` with a CSS selector, a short text snippet and the rect.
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
