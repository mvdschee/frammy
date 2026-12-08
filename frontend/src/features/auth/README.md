# auth feature

Frontend half of the auth flow. Backend contract lives in
`src/services/web/handlers/auth.rs`.

## Cookie model (why there is no token handling here)

- `jwt_token`: access token, 15 min, path `/`.
- `refresh_token`: 7 days, path-scoped to `/api/v1/auth` (so the browser only
  sends it to auth endpoints), rotated on every use — one-time use.
- Both are httpOnly + `SameSite=Strict`: JS can never read them. All calls are
  same-origin with `credentials: "same-origin"`; the browser does the rest.

## How the session is discovered

`/auth/me` is the only identity endpoint (`{email, name, role}`), 401 means
guest. `useAuth.init()` probes it once at app start; on 401 it tries
`refresh()` once before declaring `state === "guest"`. A probe (null on 401)
instead of a throwing call, because "not logged in" is a normal state here.

## Keeping the session alive

The access cookie dies after 15 min, so a tab left alone would come back to
401s. `useAuth.ensureSession()` is the gate: it re-verifies (rotate via
`refresh()`, then probe `/me`) whenever the last check is older than 10 min —
comfortably inside the TTL. It runs from the router guard before every
navigation, and `startSessionWatch()` (installed in `app/plugins.ts`) triggers
it on `visibilitychange`, window focus, and a 10 min interval while the tab is
visible. A session confirmed dead outside the guard (watcher path) hard-
redirects to `/login`; on the guard path the guest redirect handles it.

## First-run flow

`GET /auth/state` is a public probe returning `{first_run: bool}` (true while
the users table is empty). The router guard sends guests to `/setup` then,
where `SetupPage` collects email + password; submitting calls `login()`,
which creates the admin account on an empty DB (`src/core/handlers/auth.rs`
"first login" path). From there the guard continues into `/welcome`. The
probe result is cached per guest session and dropped once first-run is seen,
so the next navigation re-checks.

## Admin

The first account ever created (via login or /setup on an empty DB) is the
admin; everyone else registers through the whitelist. Role is only in the DB,
and `/auth/me` reads it there — never trust a role from a JWT claim.

## Signup

`SignupPage` at `/signup` calls `POST /auth/register`: invite-gated
server-side by the whitelist (non-invited emails are refused generically,
and a successful signup consumes the invite entry). There is no email
delivery in v1, so the admin shares the URL out-of-band. The name is
optional and sent only when non-empty.

`/setup` collects a name too: `login()` creates the admin account nameless,
so `SetupPage` patches the name via `PATCH /auth/me` right after login.
`PATCH /auth/me` (`updateName` here) is also the editor behind the name row
in the settings' Account tab.

## Login layout

The login page follows the claude.ai split layout: brand + serif headline +
form card on the left, inset rounded photo panel on the right (hidden under
60rem). The photo is `frontend/public/login.jpg`; without it a dark gradient
shows. Note the primary button is light (`--text` on `--bg`), matching that
design, unlike the accent-filled buttons elsewhere.

## Routing

The guard in `src/app/router` (app-level composition) redirects guests to
`/login` and uses this composable's `init()` (idempotent) before deciding.
After login the page pushes `/`; the guard sends admins without provider keys
to `/welcome`.

## Errors

Wire errors are generic ("invalid credentials"); the page maps them to a
single `auth.errorInvalid` i18n key. Errors are stored as i18n keys and
rendered through `t()` (the ChatPage pattern).
