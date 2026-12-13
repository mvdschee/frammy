# admin feature

Admin-facing surfaces: the first-run welcome form and the settings modal's
Admin tab (instance provider configuration + whitelist management). Backend:
`src/services/web/handlers/instance_settings.rs` (settings document, model
listing), `src/services/web/handlers/providers.rs` (keys) and
`src/services/web/handlers/auth.rs` (whitelist).

## Key decision: keys are personal

Provider keys are **per account** (`PUT /providers/{provider}/key` scopes on
the JWT subject): a key belongs to the user who saved it and is used only for
their chats. They are never global. The welcome form deliberately does _not_
collect keys — it only picks the instance's default provider and model
(server-stored: the account's settings document via GET/PUT `/user/settings`,
applied by `shared/config/settings.ts`; historically localStorage, that
predecessor is gone). Key entry lives in the
Settings modal (`features/admin/components/settings/SettingsModal.vue`) with the
wording "keys are personal".

## Shared settings surface

The settings modal (`features/admin/components/settings/`) is the big settings surface with
left-nav sections (Account, Personalisation, API keys, Language, Admin). The
provider configuration form lives in `features/admin/components/settings/ProviderConfigForm.vue` and is used both by this
welcome flow and by the Admin tab; the form exposes `submit()`, callers
persist the snapshot. Whitelist UI is in the Admin tab
(`features/admin/components/settings/sections/AdminSection.vue`); the Account tab
(`sections/AccountSection.vue`) shows identity with the name editable via
`PATCH /auth/me` — email and role are read-only. The interface language is a
field of the account document (`language`, an ISO 639-1 code; absent = the
browser language applies) and is picked in `sections/LanguageSection.vue`.

## Welcome trigger

The router guard (`src/app/router.ts`) sends admins to `/welcome` while the
instance has no default model chosen. Skippable per account via
`dismissWelcome()`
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
