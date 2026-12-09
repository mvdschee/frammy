# admin feature

Admin-facing surfaces: the first-run welcome form and (later) whitelist
management. Backend: `src/services/web/handlers/providers.rs` (keys) and
`src/services/web/handlers/auth.rs` (whitelist).

## Key decision: keys are personal

Provider keys are **per account** (`PUT /providers/{provider}/key` scopes on
the JWT subject): a key belongs to the user who saved it and is used only for
their chats. They are never global. The welcome form deliberately does _not_
collect keys — it only picks the instance's default provider and model
(localStorage via `shared/config/settings.ts`). Key entry lives in the
Settings modal (`features/admin/settings/SettingsModal.vue`) with the
wording "keys are personal".

## Shared settings surface

The settings modal (`features/admin/settings/`) is the big Claude-style surface with
left-nav sections (Account, API keys, Admin). The provider configuration form
lives in `features/admin/settings/ProviderConfigForm.vue` and is used both by this
welcome flow and by the Admin tab; the form exposes `submit()`, callers
persist the snapshot. Whitelist UI is in the Admin tab
(`features/admin/settings/sections/AdminSection.vue`); the Account tab
(`sections/AccountSection.vue`) shows identity with the name editable via
`PATCH /auth/me` — email and role are read-only.

## Welcome trigger

The router guard (`src/app/router`) sends admins to `/welcome` while no
default model is chosen. Skippable per account via `dismissWelcome()`
(`shared/config/settings.ts`): the dismissal is a field of the account's
settings document on the server, so no device of that admin sees the form
again.

## Wire details

- Key payload is `{api_key}` (not `key`); the key value is never returned —
  `GET /providers/keys` gives `[{provider, set}]` presence only.
- Model listing (`GET /providers/{provider}/models`) is public for most
  providers; Runware's needs the caller's stored key, so its picker only
  fills in after the key is saved.
- Whitelist invites are one-time: `register` consumes the entry.
