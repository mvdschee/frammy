# Provider policy

How Frammy treats zero data retention (ZDR) and the web-fetch destination
boundary. Read this before changing a provider adapter, the search adapter, or
the admin retention controls.

## Zero data retention

Zero retention is on by default and asks the provider not to retain or train
on prompts and outputs. Each provider's behaviour follows from what its API
actually offers:

- **OpenRouter** routes the request through ZDR endpoints while the setting is
  enabled; the request fails when no ZDR endpoint matches.
- **Command Code** sends `x-cmd-zdr: 1` while the setting is enabled; the
  request fails when no ZDR-capable upstream is available.
- **Runware** has no documented ZDR switch. A request with zero retention
  enabled is refused before any network activity (chat, verification and
  background tasks alike) with a typed `provider_zero_retention` failure. An
  operator who accepts Runware's retention policy can disable zero retention
  for that provider explicitly in the admin settings.
- **Local** is the operator-controlled endpoint (`LOCAL_MODELS_URL`). It is
  explicitly trusted by deployment policy: the operator runs it and chooses
  its retention behaviour. Frammy cannot independently prove any upstream
  provider's retention behaviour; that verification remains deployment
  policy and vendor due diligence.

ZDR refusals surface as a typed provider error (`provider_zero_retention`);
verification records them as `zdr` and stores no raw provider text.

## Provider error reporting

Provider and search failures are typed (`ProviderError`: authentication, rate
limit, zero-retention unsupported, invalid request, invalid response,
transport, timeout, response limit exceeded). REST and SSE surfaces expose
only a stable machine code and a generic message; raw provider bodies,
HTTP diagnostics, internal URLs and text that could echo prompts or user
content are never returned, logged or stored. Non-success bodies are read to
a bounded prefix solely to classify the failure (for example a documented
zero-retention rejection wording), then discarded. Model verification stores
the typed status and a generic detail, not provider text.

## Web fetch destination policy

`web_search` and `web_fetch` go through the search provider (Tavily today).
Tavily is the intended destination-policy boundary: it owns the outbound
network access and is expected to enforce its own private-address, redirect
and metadata protections.

Frammy applies local validation as defense in depth only:

- scheme must be `http` or `https`;
- the URL is bounded in length;
- literal local/private hosts (for example `localhost`, loopback, RFC 1918,
  link-local, unique-local and carrier-grade NAT addresses) are rejected.

That local check does **not** resolve hostnames and does **not** prove
Tavily-side safety: DNS can still resolve a hostname to a private address, and
redirect handling happens inside the search provider. Whether Tavily's
private-network and redirect defenses match this deployment's policy must be
verified with the vendor or in the deployment configuration; Frammy cannot
prove it locally.

Search and fetch responses are bounded in body size, hit count and field
length, and the tool output is wrapped as untrusted data for the model. Those
bounds limit resource use and prompt-injection surface; they are not a
substitute for the provider's destination policy.
