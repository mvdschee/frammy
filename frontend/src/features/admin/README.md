# admin feature

Admin-facing surfaces: the first-run welcome form and (later) whitelist
management. Backend: `src/services/web/handlers/providers.rs` (keys) and
`src/services/web/handlers/auth.rs` (whitelist).

## Key decision: keys are personal

Provider keys are **per account** (`PUT /providers/{provider}/key` scopes on
the JWT subject): a key belongs to the user who saved it and is used only for
their chats. They are never global. The welcome form deliberately does _not_
collect keys — it only picks the instance's default provider and model
(localStorage via `shared/config/settings.ts`). Key entry lives in
`/settings` with the wording "keys are personal".

## Welcome trigger

The router guard (`src/app/router`) sends admins to `/welcome` while no
default model is chosen. Skippable for the session via `dismissWelcome()`
(router module).

## Wire details

- Key payload is `{api_key}` (not `key`); the key value is never returned —
  `GET /providers/keys` gives `[{provider, set}]` presence only.
- Whitelist invites are one-time: `register` consumes the entry.
