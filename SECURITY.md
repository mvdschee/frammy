# Security

## Reporting a vulnerability

Please do not open a public issue for security problems. Use GitHub's private vulnerability reporting instead:

https://github.com/mvdschee/frammy/security/advisories/new

Include a description of the issue, steps to reproduce, the affected version or image tag, and the impact you can see.

## Scope

Reports about the code in this repository are in scope. Issues in third-party model providers, your reverse proxy, or your hosting provider are not.

## Notes

- **Setup and invites.** On first run with no accounts, the server prints a one-time setup token at info level and keeps only its SHA-256 hash in memory. It is never exposed through an API endpoint, and restarting before setup rotates it. Later accounts join through invite links bound to an email: only the invite token's hash is stored, the admin sees the URL once, reinviting rotates it, and removing the email revokes it. Legacy invites without a hash cannot register.
- **Sessions.** Access and refresh tokens are bound to a server-side session allowlist and a per-user session version. Logging out deletes the session and its refresh tokens; presenting an already-rotated refresh token revokes that session; a session expires 7 days after its last refresh and at most 30 days after login. A password reset bumps the session version and invalidates every existing access, refresh and preview token. Old tokens fail closed once after deployment. Password-reset tokens are one hash-only row per account, bound to the session generation it was issued under and valid for one hour; the plaintext token is printed at info level for operator handoff because email delivery does not exist yet.
- **HTTP edge.** Unsafe API methods require an exact, allowlisted `Origin` matching `ALLOWED_ORIGINS`. Origins are validated as scheme/host/port; mixed http/https lists and non-loopback http origins are rejected at startup. Auth cookies are `HttpOnly`, `SameSite=Strict`, and `Secure` whenever the configured origins are https, and HSTS is sent for https-only deployments. `TRUST_PROXY` (`off`, `cf`, `x-forwarded-for`) selects one visitor-IP header; missing or malformed selected headers fail closed, and there is no peer-CIDR allowlist, so enable it only when the port is reachable exclusively through that proxy. Requests are rate limited before auth by client IP and again per endpoint.
- **Concurrency budgets.** At most 16 reply runs (4 per account) and 64 live SSE subscribers (16 per account, 8 per run) may be active at once; over-budget replies and stream attaches get 429. Password hashing (4 at once), upload image decoding (2), and Chromium preview captures (2) run behind process-wide gates; excess CPU work waits for a free slot.
- **At rest and on disk.** Provider API keys are encrypted at rest, stored per account, and never returned by the API. The database is encrypted with SQLCipher; its keyfile lives next to it in the data directory with private permissions (`0700` directories, `0600` files). Every user-derived path is resolved through a confined directory handle, rejecting traversal, symlinks and non-regular files; static assets are served from a separate non-overlapping root without listings or symlink following. Protect the data directory with filesystem permissions and backups.
- **Providers and tools.** Provider failures are exposed as stable codes with generic messages; raw provider bodies and diagnostics never reach clients or logs. Zero data retention is on by default: Runware refuses requests with zero retention enabled before any network call, and the local provider is trusted by operator deployment policy. Frammy cannot independently prove any upstream provider's retention behaviour. Tavily is the intended destination-policy boundary for `web_search`/`web_fetch`; Frammy rejects literal private URLs and bounds responses as defense in depth but cannot prove Tavily's private-network or redirect handling locally. Web and search tool output is labelled to the model as untrusted data. There is no tool-approval gate, and backups do not prevent prompt-injection exfiltration.
- **Container and preview.** The container runs as nonroot uid/gid `10001`. `render_preview` uses `chrome-headless-shell` with its sandbox enabled and never passes `--no-sandbox`; the bundled seccomp profile allows the user namespaces Chrome needs. This reduces attack surface but is not a filesystem or network sandbox: a model-written page can still reference local `file://` paths until the planned microVM isolation lands.
- **Topology.** Frammy supports one process per data directory. Sessions, live streams and rate limits live in process memory and are not shared across replicas.
- Never include real user data, API keys or conversation content in a report. Use synthetic examples that convey the same problem.
