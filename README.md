# Frammy

The selfhosted AI workspace: chat with your agents, create designs, refine writing, and more. With your own models from any provider*. No lock-in, built in the open.

<p align="center"><img src="frammy.png" alt="" /></p>

## Status

Frammy is under development. The goal right now is a product that works, with the main features in place. Design and polish come later. We add what we need first and make it look good after.

## Why

Frontier lab models have made it easy to whip up a new web design in a webapp and connect it with your CLI locally to build the code. That's impressive. But it's a closed system.

I've seen dubious decisions from those leading companies that don't benefit us in the long term. I don't want to find out that I can't build it my way because they decided it's not allowed.

For that reason, we need an open version. It should let us pick our own models and providers* while still making great products with the same ease.

*Supporting every provider might not be possible, but the selection should be big. That's a long-term goal. We’ll start with OpenRouter and similar providers.

## Calls to models

Inference comes from your configured providers' APIs, so certain events trigger a call to a model.

| Call type          | model                                                                        | Notes                                                                                                           |
| ------------------ | ---------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Chat message       | the conversation's selected model                                            |                                                                                                                 |
| Tasks (compaction, titles) | the provider's task model, or the chat's own model when none is set | Compaction runs in the background on a conversation's first message. Pick a cheap task model per provider in the admin. |
| Instruction gather | the task model of your default provider, or your default model               | Revises your system instruction from your memory files, on request from the settings page.                       |
| Local tasks toggle | always the local provider's task model                                       | The account's "Run tasks on your local model" toggle in the settings: the tasks above cost nothing. Shown only when the admin picked a task model for the local provider. |
| Model verification | the model being tested                                                       | One minimal request when you press "Test" in the admin, using your own API key and preferences.                  |

## Quick start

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
make dev

# terminal 2: frontend on http://localhost:5173
make dev-ui
```

All settings have defaults, so no environment variables are required. The API listens on `127.0.0.1:8080` and the frontend proxies `/api` requests to it. Data and keys live in `.data/` in the project root. To change any of this, set `HOST`, `PORT`, `ALLOWED_ORIGINS`, `TRUST_PROXY`, `DATA_DIR`, `ASSETS_DIR` or `RUST_LOG`. `JWT_SECRET` is optional; the app generates a keyfile for you.

## Run with Docker or Podman

Frammy is available as a multi-arch image on GHCR. The image serves both the API and the web UI on port 8080, so one container is all you need:

```sh
docker run --rm -p 8080:8080 -v frammy-data:/app/data ghcr.io/mvdschee/frammy:latest
```

Or with compose (`docker compose up -d`, or `podman-compose up -d`), using the [`compose.yaml`](compose.yaml) in this repo:

```sh
curl -O https://raw.githubusercontent.com/mvdschee/frammy/main/compose.yaml
docker compose up -d
```

Then open http://localhost:8080.

Everything (the encrypted database, its keyfile and the JWT key) is stored in the mounted volume, so upgrades keep your data. Set `ALLOWED_ORIGINS` to the origin you browse Frammy on. When it's an `https://` origin, auth cookies are served with the `Secure` flag (the case when you put a reverse proxy with TLS in front). Behind such a proxy, also set `TRUST_PROXY=true`: the server then takes each visitor's IP address from the proxy's headers for rate limiting and logging. Leave it off when Frammy is reachable directly, because otherwise anyone could fake that address by sending the headers themselves. `JWT_SECRET`, `PORT` and `RUST_LOG` can be set the same way.

### Local models (Ollama, LM Studio)

Set `LOCAL_MODELS_URL` to an OpenAI-compatible endpoint on your own machine or network for example: `http://127.0.0.1:1234/v1` for LM Studio or `http://localhost:11434/v1` for Ollama. The `local` provider then appears in the admin settings like any other; it needs no API key unless the server requires one (LM Studio's optional authentication does; save that token as the `local` provider's key in the API keys settings), and the UI shows an Online/Offline check since the server may be unreachable when the machine it runs on sleeps or disconnects.

Pick a model with a context window of 128k tokens or more for the local provider's task model: the background tasks it runs (instruction gather, compaction, memory extraction) send sizeable prompts — the instruction gather alone carries the account's whole memory tree, which can reach 256 KiB — and a smaller window makes them fail or cut content short.

## License

Copyright (c) 2026 Max van der Schee. Licensed under the [EUPL-1.2](LICENSE).
