# usage feature

The usage panel in the settings modal: token and spend charts per month,
stacked by task type (what the calls were for), plus a per-provider summary.
Backend: `src/services/web/handlers/usage.rs` (`GET /usage?months=N`) and
`src/core/handlers/usage.rs`.

## Contract

Chat usage lives on assistant message rows (`prompt_tokens`,
`completion_tokens`, `cached_tokens`, `cost_usd`), frozen at save time; the
report joins messages to conversations to group by provider. Background-task
usage (title, compaction, instruction, verification, memories) has no
message row and lives in the `usage_events` ledger, tagged `task_type`.
Per-field nullable columns mean "not reported", never a silent zero:

- `prompt_tokens` / `completion_tokens` / `cached_tokens` are `null` when the
  provider does not report tokens (today Runware image tasks later; chat
  providers always report them).
- `cost_usd` is `null` when neither the provider reported cost nor rates were
  configured for the model.
- `estimated` is true when a cost was computed locally from the pricing table
  (CommandCode, Local); OpenRouter and Runware report exact USD.

## Charts

Two summary cards show the window total for tokens and spend, with a stacked
bar strip over a rolling six-calendar-month window built on the client (UTC),
so months without activity still keep a slot and a baseline mark. Bars segment
by `task_type` (`task_months`: chat rows from `messages` labeled `chat`, the
rest from the ledger); task colors come from the `--hz-*` horizon ramp, labels
from `usage.task.*` i18n keys. Hovering or focusing a month opens a tooltip
with the month total and per-task breakdown. Tasks with `null` tokens are
absent from the token strip (not zero-padded); tasks with `null` cost are
absent from the spend strip. The provider list below names what is missing and
why ("rates are set in admin settings") instead of showing zero.

## Related

Admin model pricing CRUD lives in `features/admin/` (`PricingSection.vue`,
`api/settings.ts`); it writes the table the backend uses to compute costs for
providers that do not report rates. The admin model-list refresh seeds
published rates and never overwrites manual rows; the ordinary model GET stays
read-only.
