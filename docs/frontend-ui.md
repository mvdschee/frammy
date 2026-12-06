# Frontend UI guide

The conventions for `frontend/`. Read this before working in any frontend
domain; it should prevent a full file search every session.

## Stack

Vite + Vue 3 (`<script setup lang="ts">`) + TypeScript + sass. vue-router
(`src/app/router`) for URL structure; no state library, no component
library. `@` aliases `src`.

## Layout

```
frontend/src/
  main.ts                 # entry: createApp, installPlugins, mount — nothing else
  app/                    # app-general: router/, plugins.ts (bootstrap registration)
  App.vue                 # shell (<RouterView />)
  style.scss              # global design tokens (CSS variables)
  i18n/
    index.ts              # t(), useLang(), setLang() — hand-rolled, dot-path keys
    lang/{en,nl}.json     # all UI strings
  features/<name>/        # one slice per domain
    api/                  # typed fetch wrappers for this domain's endpoints
    components/           # components scoped to this feature
    composables/          # state + logic composables
    pages/                # top-level page components
    utils.ts constants.ts # flat files when small; folders only when they grow
    README.md             # domain knowledge not in the code (see below)
  shared/                 # cross-feature code; subdirs per kind (config/, components/)
```

`src/app/` is for anything app-general that isn't a feature: the router and
the plugins bootstrap (`app/plugins.ts` registers every plugin; `main.ts`
stays a two-liner).

## Hard rules

1. **A feature never imports from another feature.** If something is needed in
   two features, it moves to `shared/` (a composable, component, api helper,
   constant — whatever fits). Feature-to-feature imports are a bug.
2. **Every `features/<name>/` and `shared/` subdir has a `README.md`** holding
   domain knowledge that isn't in the code: decisions made, why, gotchas,
   backend contract notes. Read it before working in that domain; update it
   when you learn something.
3. **`utils.ts` and `constants.ts` sit flat in the feature** when they are
   small. Only introduce `utils/` / `constants/` folders when a file actually
   grows.
4. **UI text never lives inline**: every user-facing string is a `t("x.y")`
   key in `i18n/lang/{en,nl}.json` (both languages). A missing key renders the
   key itself, so typos are visible — don't paper over them.

## Patterns

- **API module**: one file per backend area, built on `request<T>` /
  `requestVoid` from `shared/utils.ts` (same-origin `/api/v1`, `credentials:
  "same-origin"`, throws on non-OK). Reference: `features/chat/api/chat.ts`.
  Auth is cookie-based (httpOnly), so no token handling in the client.
- **State composables**: module-level refs inside the composable file so all
  callers share one instance. Reference: `shared/config/settings.ts`
  (`useSettings`). Use `useStorage` (vueuse) for persisted settings.
- **Routing**: `src/app/router` owns routes (`/login`, `/welcome`, `/`)
  and the guard that wires auth state + admin key presence into navigation.
  Pages toggle their own sub-states with local state (see `ChatPage`: hero vs
  thread). App-level composition (auth + admin) lives in the router guard, not
  inside features.
- **Streaming**: SSE is parsed manually in the api module (`sendMessageStream`
  in `features/chat/api/chat.ts`); event unions live next to it.
- **Auth state**: `features/auth/composables/useAuth.ts` exposes shared
  module-level refs (`state: checking | guest | authed`, `me`, `isAdmin`);
  `init()` is idempotent (cached promise) so the router guard and app start
  can both call it.

## Design tokens

`src/style.scss` defines the dark palette; scoped `<style lang="scss">` blocks
use these variables only — never hardcode colors.

| Token | Value | Use |
|---|---|---|
| `--bg` | `#1f1e1d` | page background |
| `--sidebar` | dark | sidebar column |
| `--raised` | lighter dark | cards, inputs, panels |
| `--border` | subtle | 1px borders |
| `--text` | `#f5f2ea` | primary text |
| `--muted` | dim | secondary text, disclaimers |
| `--accent` | `#7034d1` | primary buttons, highlights |
| `--danger` | `#e07b56` | errors, destructive |
| `--hover` | `rgba(255,255,255,.06)` | hover states |
| `--display` | Charter/Georgia serif | display headings |

Typography: display headings use `--display` (serif); body text is the
system-ui stack. Screen anatomy that repeats: centered column with display
heading (login, chat hero, welcome), form rows as `--raised` inputs on
`--border`, primary action in `--accent`, errors inline in `--danger`.

## Backend contract notes

- Base URL `/api/v1` (proxied to `:8080` in dev via `vite.config.ts`).
- Cookies: `jwt_token` (15 min, path `/`) and `refresh_token` (7 d, path
  `/api/v1/auth`), both httpOnly `SameSite=Strict` — JS can't read them.
  `POST /auth/refresh` rotates both; the frontend tries it once on a 401
  before declaring the session dead.
- `GET /auth/me` → `{email, name, role: "admin" | "user"}`; 401 = guest.
- `GET /providers/keys` → `[{provider, set}]` (presence only, never the key).
  "Allowed provider" = one where the admin stored a key.
- Errors: JSON `{"error": "..."}`; status codes: 401 auth, 403 forbidden
  (non-admin), 409 email exists, 429 rate limit.
