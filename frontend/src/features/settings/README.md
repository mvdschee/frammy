# settings feature

The settings surface: the settings modal (left nav of sections) and the
account's settings document — the per-user state every feature reads. Backend:
`src/services/web/handlers/instance_settings.rs` (GET/PUT `/user/settings`),
`src/services/web/handlers/auth.rs` (`PATCH /auth/me` for the account name)
and `src/services/web/handlers/providers.rs` (personal keys).

Not here: the Admin tab and the personalisation section render components from
`features/admin/` and `features/personality/`; instance policy (the instance
settings document, provider config, whitelist) stays in `features/admin/`.

## The account settings document

`api/userSettings.ts` owns the account's server-stored document
(`UserSettingsDto`) and its in-memory reflection (`useSettings`): the model
pick new conversations start on, the welcome dismissal, the global system
instruction and the interface language. The server is the source of truth —
no localStorage — so the settings follow the account to every device; the
router guard loads the document once per session. Writers PUT the whole
document (the loaded `doc` ref is the base), so adding a field is additive.

Fields live here even when their editor is elsewhere, because they are fields
of the account document: `system_instruction` (edited by personality's
instruction editor), `language` (`sections/LanguageSection.vue`),
`welcome_dismissed` (the admin welcome gate reads it).

## The modal

`components/SettingsModal.vue` is the shell: left nav of sections, sections
mount on selection (fresh data each time), focus trap and Escape close. The
Admin tab is role-gated (`useAuth().isAdmin`). A section can teleport a deeper
view into `#settings-layer` (the modal's full-panel takeover) — personality's
memory browser does this.

## Sections

- `GeneralSection.vue` — the model defaults: the default chat model picker
  (saved on the account document), the read-only task model resolved from the
  admin's instance settings, and a placeholder row for the image model until
  the admin side provides one.
- `AccountSection.vue` — identity; name editable via `PATCH /auth/me`, email
  and role read-only, with the interface language underneath it
  (`LanguageSection.vue`, persisted on the account — not its own tab).
- `TaskSection.vue` — the local-tasks and background-memory toggles; the
  same tab renders `CompactionSection.vue` under it (the background-compaction
  toggle and the recent compaction runs).
- `ApiKeysSection.vue` — personal provider keys via `features/admin/api`,
  grouped by provider kind (chat, search, image) from
  `shared/config/providers.ts` (see the admin README).
- `UsageSection.vue` (from `features/usage/`) — the caller's per-month token
  and spend charts plus a provider summary, from `GET /usage?months=N`.

## Cross-feature dependencies

- settings → admin: `AdminSection.vue`, `api/admin.ts` (keys),
  `constants.ts` (provider options), and chat's instance-document reads stay
  on `admin/api/settings.ts`.
- settings → auth: `useAuth` (role gating, account identity).
- settings is depended on by chat (`useSettings`, `saveUserSettings`) and
  personality (the account document's type and writers).
