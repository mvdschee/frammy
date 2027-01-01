# Frammy

[![CI](https://github.com/mvdschee/frammy/actions/workflows/ci.yml/badge.svg)](https://github.com/mvdschee/frammy/actions/workflows/ci.yml)
[![Release](https://github.com/mvdschee/frammy/actions/workflows/release.yml/badge.svg)](https://github.com/mvdschee/frammy/actions/workflows/release.yml)
[![License: EUPL-1.2](https://img.shields.io/badge/license-EUPL--1.2-blue.svg)](LICENSE)
[![Container](https://img.shields.io/badge/ghcr.io-mvdschee%2Fframmy-blue)](https://github.com/mvdschee/frammy/pkgs/container/frammy)

**A self-hosted AI workspace you own.** Chat with an assistant that uses tools, remembers you through memories and searches the web. It runs on your machine with the models and keys you choose, and keeps long conversations affordable.

<p align="center"><img src="frammy.png" alt="Frammy workspace" /></p>

## Why Frammy

The frontier chat apps have made it easy to design a new web app in a chat window in minutes. That's impressive. But the system around them is closed: the model, the memory, the limits, the price and the rules can change under you. I've seen decisions from the leading companies that don't benefit us in the long term. I don't want to find out one day that I can't build something my way because a company decided it isn't allowed.

Frammy is the open version. Pick your own models and providers, keep your chats and memory on your own machine, and use a workspace that stays yours when a provider changes its terms.

## Features

- **Chat.** Replies stream in, and reasoning shows up when the model sends it. Markdown and code blocks are highlighted, images can be attached, and you pick the model and effort per conversation and can change them between messages. You can stop a live reply and reconnect to the stream.
- **Tools.** Each conversation has a small workspace where the assistant can list, read and write files, and it can share a file back into the chat as a card. `bash` runs shell commands inside a bubblewrap sandbox in that workspace, with python3, pip, node and npm available and the network on for pip and npm; project files appear read-only at `/project` when the chat works in an artifact folder. `view_image` loads an image from the workspace, including an attachment, after it has left the context. When the admin enables web search and you save a Tavily key, `web_search` and `web_fetch` are available too.
- **Memory.** Memories are markdown files on disk with frontmatter and `[[wiki links]]`. Each chat gets your profile and a one-line index of every memory, and the assistant reads the full file when it needs it. It writes and deletes memories with tools during a chat, and an opt-in background pass extracts new ones from conversations. In the settings you can edit files, import a folder, export the tree as a zip, and restore deleted ones from the trash.
- **Instruction.** The system instruction is one text per account, separate from memories, and goes into every chat. "Gather preferences" asks a model to revise it from your memory tree and returns a line-by-line diff. Nothing changes until you accept it.
- **Compaction.** A chat is measured against the model's real context window. Raw messages stay in the database; compaction only changes the view sent to the model. The summary keeps goals, constraints, decisions, artifacts, open threads and verbatim anchors like paths, versions and error strings. Background compaction can run on idle chats when enabled, "Compact now" does the same on a live chat, and a hard cap stops a send before the model overflows.
- **Providers.** OpenRouter, Command Code, Runware and any local OpenAI-compatible server like Ollama or LM Studio. Keys are stored per account and only used for that account's requests. Each provider is configured by the admin, with zero data retention on by default. Model verification is admin-only: one small request per model to check it works under those settings, including zero retention. Each provider can have its own task model for background work, and an account can send those tasks to the local model so they use no cloud tokens.
- **Usage.** Tokens and spend are recorded per message, per provider and per month. Account totals show when the provider reports them; otherwise an admin can enter pricing. A value the provider did not report stays missing instead of turning into zero, and a computed cost is marked estimated.
- **Accounts and data.** First-run setup creates the admin and requires the one-time setup token printed in the server log. More accounts come from single-use invite links bound to an email, shown once to the admin. Each account has its own keys, settings and usage. Logging out ends the session server-side, and a password reset signs every device out. One data directory holds the encrypted SQLite database (SQLCipher), keyfiles, workspaces and memories, and one binary serves the API and UI. Deleted chats and memories go to the trash with an undo. Expensive endpoints are rate limited, keys stay out of API responses, and conversation content doesn't go into logs.

## Where this is going

Chat is the first part. The goal is feature parity with Frontier labs: artifacts for design and design systems, plus a writing workspace that takes an article from first draft to final edit.

On the writing side, I want an editor where I type the whole piece myself and ask the AI for help only where I want it, filling in a missing section or drafting a body. Built-in writing skills can then improve the draft, and a tone-of-voice and writing-style profile keeps that help in my own voice instead of flattening it into generic slop.

Artifacts, design work and the writing editor with style skills are not built yet. They are the next milestones, built on the same workspace, data directory and provider setup as chat.

## Providers

| Provider                   | Chat | Account totals | Notes                                                              |
| -------------------------- | ---- | -------------- | ------------------------------------------------------------------ |
| OpenRouter                 | Yes  | Yes            | Tokens and exact USD reported in the stream.                       |
| Command Code               | Yes  | No             | OpenAI-compatible; costs computed from the admin pricing table.    |
| Runware                    | Yes  | Yes            | OpenAI-compatible; balance and rolling usage.                      |
| Local endpoint             | Yes  | No             | Set `LOCAL_MODELS_URL`; no API key unless the server requires one. |

Provider settings are admin-only: enabled, allowed models, context windows, task model, default model, and zero data retention. Zero data retention is on by default and asks the provider not to keep or train on prompts and outputs. OpenRouter and Command Code route only through zero-retention endpoints while it is enabled, and the request fails if none is available; Runware has no documented zero-retention switch, so requests are refused while the setting is on. The local endpoint is operator-controlled and trusted by deployment policy; Frammy cannot independently prove any upstream provider's retention behaviour (see [docs/provider-policy.md](docs/provider-policy.md)).

Model verification is also admin-only. It sends one small request per selected model with the admin's key and the provider's zero-retention setting, and stores the outcome as ok, no zero-retention endpoint, or an error. That way a model that does not work under the instance settings shows up before normal chats hit it.

Web search and page fetching use Tavily (`web_search`, `web_fetch`). Tavily is the destination-policy boundary; Frammy rejects literal local/private URLs and bounds responses as defense in depth, but cannot prove Tavily's private-network or redirect defences locally (see [docs/provider-policy.md](docs/provider-policy.md)).

## Quick start

### Docker or Podman

Frammy is available as a multi-arch image on GHCR. The image serves both the API and the web UI on port 8080, so one container is all you need:

```sh
curl -O https://raw.githubusercontent.com/mvdschee/frammy/main/.docker/seccomp-chromium.json
docker run --rm --security-opt seccomp=./seccomp-chromium.json -p 8080:8080 -v frammy-data:/app/data ghcr.io/mvdschee/frammy:latest
```

While no account exists, the server prints a one-time setup token in its log (`docker logs <container>` for Docker). Open http://localhost:8080, paste that token into the first-run setup form, and create the admin account. Restarting before setup completes prints a new token.

Or with compose (`docker compose up -d`, or `podman-compose up -d`), using the [`compose.yaml`](compose.yaml) in this repo:

```sh
curl -O https://raw.githubusercontent.com/mvdschee/frammy/main/compose.yaml
mkdir -p .docker && curl -o .docker/seccomp-chromium.json https://raw.githubusercontent.com/mvdschee/frammy/main/.docker/seccomp-chromium.json
docker compose up -d
```

Everything (the encrypted database, its keyfile and the JWT key) is stored in the mounted volume, so upgrades keep your data. The image runs as nonroot uid/gid `65532`. A new named volume inherits that ownership from the image; if you use a bind mount instead, `chown -R 65532:65532` the host directory before starting. Upgrading from an older image, which ran as uid `10001`, needs that chown once on the existing volume before the new container starts:

```sh
docker run --rm --user root --entrypoint chown -v frammy-data:/data ghcr.io/mvdschee/frammy:latest -R 65532:65532 /data
```

Run one Frammy process per data directory: sessions, live streams and rate limits live in process memory, so multiple replicas would not share them. In production, put the app behind TLS and set `ALLOWED_ORIGINS` to the https origin you browse Frammy on; auth cookies are then marked `Secure` and responses include HSTS. Http origins are accepted only for loopback development hosts, and mixed http/https lists are rejected at startup. Unsafe API requests must carry an exact allowlisted `Origin` header. Behind a reverse proxy, set `TRUST_PROXY` to the header that names the visitor: `cf` trusts `CF-Connecting-IP` and `x-forwarded-for` trusts the rightmost `X-Forwarded-For` entry. There is no peer-CIDR allowlist: the selected header is trusted from any caller and a missing or malformed header fails closed. Leave `TRUST_PROXY` at the default `off` unless the port is reachable exclusively through that proxy, because otherwise anyone could fake their address by sending the header themselves.

### Local development with compose

To run a locally built image against a data directory next to the checkout, use the [`compose.local.yaml`](compose.local.yaml) override together with `compose.yaml`:

```sh
docker compose -f compose.yaml -f compose.local.yaml up
```

The override builds the image from the repo's `.docker/Dockerfile` (so you test your changes, not the last release), keeps the state in `./.data` instead of the named volume, and sets `LOCAL_MODELS_URL=http://host.docker.internal:1234/v1`. Inside Docker Desktop, `host.docker.internal` is your machine; the port in the override is LM Studio's default, and Ollama serves on `11434` (also with `/v1`). On a Linux host, create `.data` and hand it to the container user before starting (`mkdir -p .data && sudo chown 65532:65532 .data`). Every hardened setting from `compose.yaml` (the read-only root, the seccomp profile and the dropped capabilities) still applies.

### From source

You need three tools on your machine:

- [Rust](https://rustup.rs) with the stable toolchain
- [pnpm](https://pnpm.io) for the frontend
- A C compiler, so Rust can build the SQLite and SQLCipher crates

Then, from the project root:

```sh
# build the backend
cargo build

# install the frontend dependencies
cd frontend && pnpm install
```

Run the two parts in separate terminals:

```sh
# terminal 1: backend on 127.0.0.1:8080
cargo run

# terminal 2: frontend on http://localhost:5173
make dev-ui
```

For a production build, `make build` builds the frontend into `frontend/dist` and then the release binary. The binary serves that directory by default. `make dev` runs the backend with auto-reload if you have `watchexec` installed.

All settings have defaults, so no environment variables are required. Data and keys live in `.data/` in the project root.

The design studio's `render_preview` tool needs a headless Chrome. The Docker image ships Debian's `chromium-headless-shell`; from source, install `chrome-headless-shell` or set `SCREENSHOT_BIN` or `CHROME_HEADLESS_SHELL_BIN`. Without a browser the tool returns a clear "no browser available" error and everything else keeps working. Chrome runs with its sandbox enabled as the nonroot container user. Docker's default seccomp profile blocks the user namespaces Chrome's sandbox creates, so pass the bundled `seccomp-chromium.json` profile (`--security-opt seccomp=./.docker/seccomp-chromium.json`; `compose.yaml` already does). On Ubuntu 23.10+ hosts that restrict unprivileged user namespaces with AppArmor, also allow them with `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0` or an AppArmor profile; hosts that enforce Docker's default AppArmor profile also need `apparmor=unconfined`, because bubblewrap's first mount is blocked otherwise. Do not add `--no-sandbox`. Rendering runs inside the bubblewrap sandbox with only the page's workspace (read-only) and a scratch directory mounted. For one capture a one-shot loopback HTTP server serves the workspace files under the same CSP as the live preview (`connect-src 'none'`, `form-action 'none'`, only the Google Fonts stylesheet and font hosts as external sources); the network namespace is shared so Chrome can reach that server and those two Google Fonts hosts, and the Chrome resolver and proxy flags block every other host and loopback port as a second layer. A model-written page cannot reach files outside the workspace, and its only possible external requests are Google Fonts styles and font files. The `bash` tool runs in the same sandbox with the network on and the workspace writable. Both need bubblewrap, which is Linux-only: from source on macOS they return a clear "no sandbox available" error and everything else keeps working, and the container gives the real behavior.

## Configuration

| Variable           | Default                              | Description                                                                                                                                     |
| ------------------ | ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `HOST`             | `127.0.0.1`                          | Address the HTTP server binds to.                                                                                                               |
| `PORT`             | `8080`                               | Port the HTTP server listens on.                                                                                                                |
| `DATA_DIR`         | `.data/` (`/app/data` in the container) | Encrypted database, keyfiles, memories, workspaces. Absolute paths are preserved; relative paths resolve from the working directory. Must not overlap `ASSETS_DIR`. |
| `ASSETS_DIR`       | `./frontend/dist` (`/app/assets` in the container) | Built SPA. When missing, the server stays API-only. Absolute paths are preserved; relative paths resolve from the working directory. Must not overlap `DATA_DIR`. |
| `ALLOWED_ORIGINS`  | `http://localhost:5173`              | Comma-separated origins allowed to call the API and send unsafe requests. Must be all https for non-loopback deployments; http is only allowed for loopback development hosts. Unsafe requests need an exact matching `Origin`. |
| `TRUST_PROXY`      | `off`                                | Which visitor-IP header to trust behind a proxy: `off`, `cf` (`CF-Connecting-IP`), or `x-forwarded-for` (rightmost `X-Forwarded-For`). The selected header is trusted from any caller and missing/malformed values fail closed; enable only when the port is reachable exclusively through the proxy. |
| `JWT_SECRET`       | generated `jwt.key` in `DATA_DIR`    | Optional HS256 override, at least 32 bytes. One process per data directory; do not share sessions across replicas. |
| `LOCAL_MODELS_URL` | unset                                | OpenAI-compatible endpoint for the `local` provider. Unset disables the provider.                                                               |
| `SCREENSHOT_BIN`   | unset                                | Path to the headless browser executable (normally `chrome-headless-shell`) for `render_preview`, overriding PATH and standard install paths.    |
| `CHROME_HEADLESS_SHELL_BIN` | unset                       | Path to `chrome-headless-shell` for `render_preview`, overriding PATH and standard install paths.                                               |
| `RUST_LOG`         | `frammy=info,tower_http=info`        | Log filter.                                                                                                                                     |

## Limits

- **Uploads:** 25 MiB per file, one file per multipart request.
- **Account storage:** 5 GiB and 50,000 files/directories across workspaces, projects, artifacts and memories.
- **Attachments:** at most 4 per message and 64 pending uploads per conversation. Images sent inline to the model are capped at 5 MiB each and 10 MiB per message; older attachments are referenced as bounded metadata instead of being re-read.
- **Messages:** 64,000 characters; the hard-cap gate blocks an oversized turn before it reaches the provider. Bulk conversation operations accept at most 500 ids.
- **Memory tree:** 64 KiB per file, 200 files and 256 KiB total.
- **Request bodies:** 1 MiB JSON (2 MiB for memory import, 30 MiB for uploads). Provider and search responses, SSE streams and tool-call payloads have explicit bounds.

## Local models (Ollama, LM Studio)

Set `LOCAL_MODELS_URL` to an OpenAI-compatible endpoint on your own machine or network, for example `http://127.0.0.1:1234/v1` for LM Studio or `http://localhost:11434/v1` for Ollama. The `local` provider then appears in the admin settings like any other. If the server requires authentication (LM Studio's optional auth does), save that token as the `local` provider's key in the API keys settings. Otherwise no key is needed. The UI checks Online/Offline status, since the server can be unreachable while its machine sleeps or disconnects.

Pick a model with a context window of 128k tokens or more for the local provider's task model. The background tasks it runs (instruction gather, compaction, memory extraction) send sizeable prompts. The instruction gather alone carries the account's whole memory tree, which can reach 256 KiB. A smaller window makes these tasks fail or cut content short.

## Calls to models

Frammy calls a model in these cases:

| Call type                                                | Model                                                               | Notes                                                                                                                                                                                                                   |
| -------------------------------------------------------- | ------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Chat message                                             | the conversation's selected model                                   | Uses the provider and key selected for the conversation.                                                                                                                                                                |
| Background tasks (titles, compaction, memory extraction) | the provider's task model, or the chat's own model when none is set | Background compaction runs on idle conversations when the account enables it. Pick a cheap task model per provider in the admin.                                                                                        |
| Instruction gather                                       | the task model of your default provider, or your default model      | Revises your system instruction from your memory files, on request from the settings page.                                                                                                                              |
| Local tasks toggle                                       | always the local provider's task model                              | The account's "Run tasks on your local model" toggle in the settings: these tasks run on your machine and use no cloud tokens. Shown only when the admin picked a task model for the local provider.                    |
| Model verification                                       | the model being tested                                              | Admin-only. One minimal request per model using the admin's key and the provider's zero-retention setting, to check the model works under the instance settings. Stored as ok, no zero-retention endpoint, or an error. |

## Documentation

- [Documentation index](docs/README.md)
- [Context compaction](docs/compaction.md): how long chats stay affordable without losing details
- [Memories](docs/memories.md): the markdown memory tree
- [Personalisation](docs/system-instruction.md): the system instruction and gather flow
- [Usage accounting](docs/usage-accounting.md): tokens, cost and pricing
- [Web search](docs/websearch.md): the search provider design
- [Provider policy](docs/provider-policy.md): zero-retention behaviour and the web-fetch destination boundary

## FAQ

**How is Frammy different from Open WebUI or LibreChat?**

Frammy is newer and has fewer integrations. Open WebUI and LibreChat have had more time to build connectors and options I don't have yet. I focus on the workspace around the assistant: memory as editable markdown files, compaction that keeps the raw messages, keys and spend per account, and visible usage. If you need a large set of integrations today, those projects are probably the better fit.

**Does it phone home?**

No. There is no telemetry. Model calls go only to the providers you configured, and conversation content is never written to log lines.

**Do I need a cloud API key?**

No. Point `LOCAL_MODELS_URL` at Ollama or LM Studio and use the `local` provider. You can also keep cloud providers for chat and run background tasks on the local model.

**Where is my data?**

Everything is under `DATA_DIR`: the encrypted database, keyfiles, conversation workspaces and the memory tree. Copy that directory to back it up.

## Status

Frammy is under development. The goal right now is a product that works, with the main features in place. Design and polish come later: we add what we need first and make it look good after. Expect rough edges, breaking changes and a growing provider list.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the development setup and checks. For security reports, see [SECURITY.md](SECURITY.md).

## License

Copyright (c) 2026 Max van der Schee. Licensed under the [EUPL-1.2](LICENSE).
