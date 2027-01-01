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
comfortably inside the TTL. A rotating refresh token is one-time use and the
cookie is shared by every tab, and the server revokes the whole session when a
consumed token is presented again, so `authApi.refresh()` is serialized: one
in-flight call per tab and a Web Lock (`auth-refresh`) across tabs.
`ensureSession()` runs from the router guard before every navigation, and
`startSessionWatch()` (installed in `app/plugins.ts`) triggers it on
`visibilitychange`, window focus, and a 10 min interval while the tab is
visible. A session confirmed dead outside the guard (watcher path) hard-
redirects to `/login`; on the guard path the guest redirect handles it.

## First-run flow

`GET /auth/state` is a public probe returning `{first_run: bool}` (true while
the users table is empty). The router guard sends guests to `/setup` then.
While the table is empty, the server generates a fresh 256-bit setup token at
startup, keeps only its SHA-256 hash in process state, and prints the plaintext
once at info level; restarting before setup rotates it and `/auth/state` never
exposes it. `SetupPage` collects the token with email, name and password;
submitting calls `login()` with `setup_token`, and `POST /auth/login` accepts
the first-admin insert only when the token matches. The name goes into the
same insert, the conditional insert keeps concurrent first logins from
creating two admins, and a losing racer reloads and logs in as the winner.
Once an admin exists, ordinary login needs no setup token. From there the
guard continues into `/welcome`. The probe result is cached per guest session
and dropped once first-run is seen, so the next navigation re-checks.

## Admin

The first account ever created (via `/setup` on an empty DB) is the admin;
everyone else registers through the whitelist. Role is only in the DB, and
`/auth/me` reads it there — never trust a role from a JWT claim.

## Signup

`SignupPage` at `/signup` reads the `token` query parameter from the invite URL,
requires it, and sends it with the entered email to `POST /auth/register`. The
token is bound to the invited email server-side, is single-use, and is consumed
on success; missing, wrong, legacy, revoked, replayed, or email-mismatched
tokens get the same generic `invalid credentials` error. The query token is
never persisted to localStorage. There is no email delivery in v1, so the admin
shares the URL out-of-band. The name is optional and sent only when non-empty.

`PATCH /auth/me` (`updateName` here) is the editor behind the name row in the
settings' Account tab. The setup form sends the admin's name in the login
payload, so it is stored atomically with the account.

## Login layout

The auth pages share `components/AuthLayout.vue`: brand lockup top-left, a
left-aligned form column (max-width 25rem), and an inset rounded panel on the
right (hidden under `variables.$xl`). All three use the same Horizon glow
rising from the bottom edge, with the ownership copy and feature chips in the
dark sky above it. The primary button is accent-filled across these pages.

## Password reset

The login card has a "forgot" mode: `POST /auth/forgot-password` creates a
one-time reset token; unknown emails get the same empty 200 (no
account-existence leak). With no email delivery in v1 the token is logged on
the host, so a self-hosted admin hands it to the user out-of-band.
`POST /auth/reset-password` consumes the token, sets the new password and
revokes all sessions. Both endpoints are rate-limited with the other
credential routes (`services/web/rate_limit.rs`).

## Routing

The guard in `src/app/router.ts` (app-level composition) redirects guests to
`/login` and uses this composable's `init()` (idempotent) before deciding.
After login the page pushes `/`; the guard sends admins to `/welcome` until
the instance has a default model (or they dismissed the welcome form on this
account).

## Errors

Wire errors are generic ("invalid credentials"); the page maps them to a
single `auth.errorInvalid` i18n key. Errors are stored as i18n keys and
rendered through `t()` (the ChatPage pattern).
