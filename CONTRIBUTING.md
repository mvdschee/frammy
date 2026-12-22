# Contributing

Thanks for taking a look at Frammy. Issues and pull requests are welcome.

## Before you start

- For anything larger than a bug fix, open an issue first so we can agree on the direction before you write code.
- Read the relevant design note under [`docs/`](docs/README.md) and the [review rules](docs/codebase/review-rules.md) before touching backend code. They describe the conventions this codebase relies on.
- Keep a pull request focused on one problem. Include tests where the change is testable.

## Development setup

You need Rust (stable), pnpm, and a C compiler for the SQLite and SQLCipher crates.

```sh
cargo build
cd frontend && pnpm install
```

Run the backend and frontend in separate terminals:

```sh
cargo run      # backend on 127.0.0.1:8080
make dev-ui    # Vite on http://localhost:5173
```

## Checks

Run the full check suite before opening a pull request:

```sh
make check
```

That runs `cargo clippy --all-targets -- -D warnings`, `cargo fmt`, the foxguard rules, and the frontend lint and format checks. Fix issues in your code; foxguard findings in `test.rs` can be ignored with the project's baseline file, but never use that to silence normal code.

For a production build:

```sh
make build
```

## Pull requests

- Describe what changed and why; link the issue if there is one.
- Keep commit messages clear and in the present tense.
- Do not include real user data, API keys, conversation content or personal details in commits, tests or screenshots. Use synthetic examples.
