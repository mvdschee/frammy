# Frammy

The selfhosted AI workspace, chat with your agents, create designs, refine writing, and more. With your own models from any provider*. No lock-in and build in the open.

## Status

Frammy is under development. The goal right now is a product that works, with the main features in place. Design and polish come later. We add what we need first and make it look good after.

## Why

Frontier lab models have made it easy to whip up a new web design in a webapp and connect it with your CLI locally to build the code. That's impressive. But it's a closed system.

I've seen dubious decisions from those leading companies that don't benefit us in the long term. I don't want to find out that I can't build it my way because they decided it's not allowed.

For that reason, we need an open version. It should let us pick our own models and providers* while still making great products with the same ease.

*Supporting every provider might not be possible, but the selection should be big. That's a long-term goal. We’ll start with OpenRouter and similar providers.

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

All settings have defaults, so no environment variables are required. The API listens on `127.0.0.1:8080` and the frontend proxies `/api` requests to it. Data and keys live in `.data/` in the project root. To change any of this, set `HOST`, `PORT`, `ALLOWED_ORIGINS`, `DATA_DIR` or `RUST_LOG`. `JWT_SECRET` is optional; the app generates a keyfile for you.

## License

Copyright (c) 2026 Max van der Schee. Licensed under the [EUPL-1.2](LICENSE).
