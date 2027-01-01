check:
	cargo clippy --all-targets -- -D warnings
	cargo fmt
	foxguard --config .foxguard.yml
	cd frontend && pnpm run lint && pnpm run fmt

build:
	cd frontend && pnpm run build
	cargo build --release


# .rustfmt.toml uses unstable options (imports_granularity), which stable
# rustfmt ignores; format with the nightly toolchain to apply them.
fmt-nightly:
	cargo +nightly fmt

dev-ui:
	cd frontend && pnpm run dev

dev:
	RUST_LOG=frammy=trace,tower_http=trace watchexec -q -c -w src --exts rs --restart "cargo run"

# Builds the local image fresh and runs it with the compose override: state in
# ./.data and the local model provider on the host (see compose.local.yaml).
preview:
	docker compose -f compose.yaml -f compose.local.yaml up --build

# tags the version in Cargo.toml and pushes it, which starts release.yml
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

release:
	@test "$$(git branch --show-current)" = main || (echo "not on main" && exit 1)
	@test -z "$$(git status --porcelain)" || (echo "working tree not clean" && exit 1)
	@git fetch -q origin main
	@test "$$(git rev-parse HEAD)" = "$$(git rev-parse origin/main)" || (echo "main is not in sync with origin, run git pull" && exit 1)
	@grep -A1 '^name = "frammy"' Cargo.lock | grep -q 'version = "$(VERSION)"' || (echo "Cargo.lock is not at $(VERSION), run cargo build" && exit 1)
	git tag -a v$(VERSION) -m v$(VERSION)
	git push origin v$(VERSION)
