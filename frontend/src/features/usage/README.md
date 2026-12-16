# usage feature

The usage panel in the settings modal: token and spend charts per month,
stacked by provider, plus a per-provider summary. Backend:
`src/services/web/handlers/usage.rs` (`GET /usage?months=N`) and
`src/core/handlers/usage.rs`.

## Contract

Usage lives on assistant message rows (`prompt_tokens`, `completion_tokens`,
`cached_tokens`, `cost_usd`), frozen at save time; the report joins messages
to conversations to group by provider. Per-field nullable columns mean
"not reported", never a silent zero:

- `prompt_tokens` / `completion_tokens` / `cached_tokens` are `null` when the
  provider does not report tokens (today Runware image tasks later; chat
  providers always report them).
- `cost_usd` is `null` when neither the provider reported cost nor rates were
  configured for the model.
- `estimated` is true when a cost was computed locally from the pricing table
  (CommandCode, Local); OpenRouter and Runware report exact USD.

## Charts

Months arrive newest-first; the panel reverses them to draw left-to-right
chronologically. Providers with `null` tokens are absent from the token chart
(not zero-padded); providers with `null` cost are absent from the spend chart.
The provider list names what is missing and why ("rates are set in admin
settings") instead of showing zero.

Provider colors come from the `--hz-*` horizon ramp (violet only, per the
theme). Provider labels are shared (`shared/config/providers.ts`) because
admin settings needs the same names.

## Related

Admin model pricing CRUD lives in `features/admin/` (`PricingSection.vue`,
`api/settings.ts`); it writes the table the backend uses to compute costs for
providers that do not report rates. Model refreshes seed published rates and
never overwrite manual rows.
