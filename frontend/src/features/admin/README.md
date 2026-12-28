# admin feature

Instance administration: the first-run welcome form, the settings modal's
Admin tab (instance provider configuration + whitelist management), the
instance settings document and provider model verification. Backend:
`src/services/web/handlers/instance_settings.rs` (instance document, model
listing), `src/services/web/handlers/providers.rs` (keys) and
`src/services/web/handlers/auth.rs` (whitelist).

Not here: the settings modal shell, the per-user settings document
(`features/settings/`) and the personal instruction + memory files
(`features/personality/`) — those live in their own domains and are rendered
by the settings modal.

## Key decision: keys are personal

Provider keys are **per account** (`PUT /providers/{provider}/key` scopes on
the JWT subject): a key belongs to the user who saved it and is used only for
their chats. They are never global. The welcome form deliberately does _not_
collect keys — it only picks the instance's default provider and model
(server-stored: the instance settings document via GET/PUT `/settings`).
Key entry lives in the settings modal's API-keys tab
(`features/settings/components/sections/ApiKeysSection.vue`) with the wording
"keys are personal".

## Shared provider config form

`components/ProviderConfigForm.vue` is the instance provider configuration
form, used by both the welcome flow (`pages/WelcomePage.vue`) and the Admin
tab (`components/AdminSection.vue`). The form exposes `submit()`, callers
persist the snapshot. It lists providers in purpose groups (`Chat`, `Search`)
from `shared/config/providers.ts`, where each option carries its `kind`
(`chat`, `search`, `image`), label and one-line purpose. Each kind has an
identity color (`--kind-*` tokens, shown as group dots); summary chips count
providers per kind plus models allowed. A
row's subtitle joins the purpose, retention and the admin's own key presence
from `GET /providers/keys` (omitted if that fetch fails). `constants.ts`
re-exports the chat providers the admin can enable; allowed provider =
provider with a stored key. Web search is the `Search` group's row.

The kind is UI metadata only: `provider_keys` is keyed by `(user_id, provider)`
with no type column, so a provider's purpose comes from the registry its id
belongs to (`RegisteredProvider` for chat, `RegisteredSearchProvider` for
search). Adding an image provider list to the shared config makes the
`Image` group appear in both API-keys and admin surfaces.

## Welcome trigger

The router guard (`src/app/router.ts`) sends admins to `/welcome` while the
instance has no default model chosen. Skippable per account via
`dismissWelcome()` (`features/settings/api/userSettings.ts`): the dismissal is
a field of the account's settings document on the server, so no device of that
admin sees the form again.

## Cross-feature dependencies

- admin → settings: welcome and the Admin tab read/write the account
  settings document through `features/settings/api/userSettings.ts`.
- settings → admin: the settings modal's Admin tab and API-keys tab render
  `AdminSection.vue` and call `api/admin.ts`.

## Wire details

- Key payload is `{api_key}` (not `key`); the key value is never returned —
  `GET /providers/keys` gives `[{provider, set}]` presence only.
- Model listing (`GET /providers/{provider}/models`) is public and read-only
  for most providers; Runware's needs the caller's stored key, so its picker
  only fills in after the key is saved. The admin form's model refresh uses
  the explicit `POST /admin/providers/{provider}/models/refresh` action, which
  also seeds published rates; the local availability poll stays on the GET.
- Model verification (`POST/GET /admin/providers/{provider}/verify`, in
  `api/settings.ts`) tests each model with the admin's key; `zdr` means no
  zero-retention endpoints for the model, and error details are generic safe
  messages rather than raw provider text.
- Whitelist invites are email-bound and one-time: `POST /admin/whitelist`
  upserts the email's invite and returns `{invite_token}` once with
  `Cache-Control: no-store`; `GET /admin/whitelist` lists emails only, and
  `DELETE /admin/whitelist` revokes the invite. `AdminSection` builds the
  `/signup?token=...` URL from `window.location.origin` and keeps it in
  component memory for copying; reinviting rotates it and reloading loses it.
- Model pricing (`GET/PUT /admin/pricing`, `DELETE /admin/pricing/{provider}/{*model}`,
  in `api/settings.ts`, rendered by `components/PricingSection.vue`): USD per
  1M tokens, all rates nullable. Rows saved by an admin are `manual` and model
  refreshes never overwrite them; seeding only writes rates for the provider's
  selected models. The manual form picks the model from the provider's live
  model list (a dropdown, never free text). Costs on messages are frozen at
  save time with the rate in effect then.
- Account totals (`GET /providers/{provider}/account-usage`) return the
  provider's own spend for the caller's key or `null` when unsupported; the
  usage panel does not require it.
- Background memories (`POST /admin/memories/run`, `GET /admin/memories/runs`,
  in `api/admin.ts`, rendered by `components/MemoryRunsSection.vue`): triggers
  one sequential memory-extraction pass over every account (202; 409 while a
  pass is running) and polls `{ running, accounts }` with every account's last
  attempt/success/error. See docs/memories.md.
- Background task run log (`GET /admin/tasks/runs`, in `api/admin.ts`, rendered
  by `components/TaskRunsSection.vue`): `{ ticks, runs }` — one in-memory
  status line per periodic job (last tick, last error) and the newest
  per-account runs (compaction, memory extraction, purge), newest first.
