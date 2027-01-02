# Frontend UI guide

The conventions for `frontend/`. Read this before working in any frontend
domain; it should prevent a full file search every session.

## Stack

Vite + Vue 3 (`<script setup lang="ts">`) + TypeScript + sass. vue-router
(`src/app/router.ts`) for URL structure; no state library, no component
library. `@` aliases `src`. Markdown rendering in chat uses marked +
highlight.js, sanitized with dompurify.

## Layout

```
frontend/src/
  main.ts                 # entry: createApp, installPlugins, mount — nothing else
  app/                    # app-general
    router.ts             # routes + navigation guard (app-level composition)
    plugins.ts            # bootstrap registration
    scss/                 # _variables.scss, _mixins.scss, base.scss, _reset.scss, style.scss
  App.vue                 # shell (<RouterView />)
  i18n/
    index.ts              # t(), useLang(), setLang() — hand-rolled, dot-path keys
    lang/{en,nl,id}.json  # all UI strings
  features/<name>/        # one slice per domain (auth, chat, admin)
    api/                  # typed fetch wrappers for this domain's endpoints
    components/           # components scoped to this feature
    composables/          # state + logic composables
    lib/                  # pure helpers for this feature (chat: markdown, attachments, lightbox)
    pages/                # top-level page components
    utils.ts constants.ts # flat files when small; folders only when they grow
    README.md             # domain knowledge not in the code (see below)
  shared/                 # cross-feature code
    utils.ts              # request/requestVoid fetch helpers
    config/               # settings.ts, breakpoints.ts
    components/           # Horizon.vue (dithered pixel-horizon glow)
    layouts/              # AppLayout.vue, Sidebar.vue
  types/vue.d.ts
```

`src/app/` is for anything app-general that isn't a feature: the router, the
plugins bootstrap and the SCSS system. `app/plugins.ts` registers every
plugin so `main.ts` stays a two-liner. Every SCSS block (SFC styles and
global sheets) gets `app/scss/_variables.scss` and `_mixins.scss` injected
via `vite.config.ts` `additionalData`; write `variables.$m`, `mixins.$gom`
directly, no `@use` needed.

## Hard rules

1. **A feature never imports from another feature.** If something is needed in
   two features, it moves to `shared/` (a composable, component, api helper,
   constant, whatever fits). Feature-to-feature imports are a bug.
2. **Every `features/<name>/` and `shared/` subdir has a `README.md`** holding
   domain knowledge that isn't in the code: decisions made, why, gotchas,
   backend contract notes. Read it before working in that domain; update it
   when you learn something. (`features/admin` and `features/auth` have one.)
3. **`utils.ts` and `constants.ts` sit flat in the feature** when they are
   small. Only introduce `utils/` / `constants/` folders when a file actually
   grows.
4. **UI text never lives inline**: every user-facing string is a `t("x.y")`
   key in `i18n/lang/{en,nl,id}.json` (all three languages). A missing key renders the
   key itself, so typos are visible; don't paper over them.

## Patterns

- **API module**: one file per backend area, built on `request<T>` /
  `requestVoid` from `shared/utils.ts` (same-origin `/api/v1`, `credentials:
"same-origin"`, throws on non-OK). Reference: `features/chat/api/chat.ts`.
  Auth is cookie-based (httpOnly), so no token handling in the client.
- **State composables**: module-level refs inside the composable file so all
  callers share one instance. Reference: `shared/config/settings.ts`
  (`useSettings`). In memory only: the server is the source of truth, so
  settings follow the account to every device; nothing is persisted in the
  browser (no localStorage).
- **Toast undo**: `useToast` carries an optional action (`toastUndo(text,
  labelKey, run)`); `ToastHost` renders the button and a countdown bar
  (`durationMs`, `UNDO_MS` = 15s). Used by chat + memory deletes: the delete
  fires the toast from `useChat.remove` / `MemorySection.removeMemory`, the
  action calls the restore endpoint and re-inserts the removed entry. Delete
  is a soft delete server-side (24h purge job) — see `.local/DECISIONS.md`.
- **Bulk confirm**: `shared/components/ConfirmDialog.vue` (teleported dialog,
  focus trap, restore) for destructive batch actions — used by the sidebar's
  chat multi-select ("Select" in the "…" menu, count bar, confirm, one undo
  toast for the batch). Interpolation has no helper: keys carry `{n}` and
  callers `.replace("{n}", …)`.
- **Routing**: `src/app/router.ts` owns routes: `/login`, `/signup`,
  `/setup`, `/welcome`, and `/` where `AppLayout` (sidebar + settings shell)
  wraps `ChatPage`. The guard wires auth state, first-run detection
  (`/setup` on an empty instance) and the welcome gate (admin + no instance
  default model + not dismissed) into navigation, and loads the server
  settings documents (instance + account) before `/` and `/welcome`. Pages
  toggle their own sub-states with local state. App-level composition
  (auth + admin) lives in the router guard, not inside features.
- **Streaming**: SSE is parsed manually in the api module (`openStream` in
  `features/chat/api/stream.ts`; POST + fetch because EventSource cannot
  POST). Event unions (`delta`, `reasoning`, `tool_delta`, `done`, `tool_done`,
  `error`, `title`) live next to it. File attachments upload via the shared
  `uploadFile` helper (multipart); `lib/attachments.ts` handles the client
  side.
- **Auth state**: `features/auth/composables/useAuth.ts` exposes shared
  module-level refs (`state: checking | guest | authed`, `me`, `isAdmin`).
  `init()` is idempotent (cached promise); `ensureSession()` re-verifies the
  session when the last check is older than 10 min (the access cookie lives
  15), and `startSessionWatch()` (installed in `app/plugins.ts`) triggers it
  on visibilitychange, focus, and a 10 min interval; a session confirmed
  dead outside the guard hard-redirects to `/login`.

## Design tokens

Two layers, both in `app/scss/`:

1. **Theme colors** are CSS custom properties in `base.scss`; scoped
   `<style lang="scss">` blocks use these variables only, never hardcode
   colors.
2. **Typography, spacing and breakpoints** are SCSS variables in
   `_variables.scss` (auto-injected into every SCSS block). JavaScript
   equivalents of the breakpoints live in `shared/config/breakpoints.ts`
   (keep in sync).

| Token                    | Value                           | Use                            |
| ------------------------ | ------------------------------- | ------------------------------ |
| `--bg`                   | `#15140f`                       | page background                |
| `--sidebar` / `--raised` | `#222125`                       | sidebar, cards, inputs, panels |
| `--action` / `--border`  | `#383547`                       | 1px borders, action surfaces   |
| `--text`                 | `#efeeea`                       | primary text                   |
| `--muted`                | `#a6a3b8`                       | secondary text, disclaimers    |
| `--accent`               | `#7034d1`                       | primary buttons, highlights    |
| `--danger`               | `#e07b56`                       | errors, destructive            |
| `--hover`                | `rgba(255,255,255,.06)`         | hover states                   |
| `--display`              | Charter/Georgia serif           | display headings               |
| `--font-mono`            | JetBrains Mono stack            | code blocks                    |
| `--hz-0` … `--hz-7`      | light `#efeeea` → ink `#15140f` | Horizon glow ramp              |

`shared/components/Horizon.vue` is the dithered pixel-horizon glow ported
from the Horizon design system; it paints its canvas bands from the `--hz-*`
ramp. Focus rings use `--hz-3`, not `--accent` (the deep accent fails 3:1 as
a focus indicator on both `--bg` and `--raised`).

Typography: display headings use `--display` (serif); body text is the
system-ui stack. Screen anatomy that repeats: centered column with display
heading (login, chat hero, welcome), form rows as `--raised` inputs on
`--border`, primary action in `--accent`, errors inline in `--danger`.

## Backend contract notes

- Base URL `/api/v1` (proxied to `:8080` in dev via `vite.config.ts`).
- Cookies: `jwt_token` (15 min, path `/`) and `refresh_token` (7 d, path
  `/api/v1/auth`), both httpOnly `SameSite=Strict`; JS can't read them.
  `POST /auth/refresh` rotates both (the refresh token is one-time use); the
  frontend tries it once on a 401 before declaring the session dead.
- `GET /auth/me` → `{email, name, role: "admin" | "user"}`; 401 = guest.
  `PATCH /auth/me` updates the name.
- `GET /auth/state` → `{first_run: bool}`, a public probe, true while no
  account exists; drives the `/setup` flow, where the setup token printed in
  the server log is required together with the new admin's email, name and
  password. `/signup?token=...` carries the email-bound invite token; it is
  never persisted to localStorage.
- `GET/PUT /user/settings` — the account's settings document
  (`default_model`, `welcome_dismissed`, `system_instruction`, `language`),
  applied by the router guard.
- `GET /providers/keys` → `[{provider, set}]` (presence only, never the key).
  Key payload is `{api_key}`; keys are personal (per account), never global.
- Errors: JSON `{"error": "..."}` with generic wording (the page maps them to
  i18n keys); 401 auth, 403 forbidden (non-admin).
