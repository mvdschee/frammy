# Screenshot engine spike — Ladybird vs Servo

Question: can Ladybird or Servo act as a lightweight, local screenshot engine for the design artifact tool instead of bundling Chromium?

This folder is a standalone Cargo project (its own `Cargo.lock`, empty `[workspace]`, no dependencies) so nothing leaks into the main crate. Delete it when the spike is done.

## Findings — 2026-12-22, macOS 27.2 arm64

Tested with Ladybird **2026.48.0** (already installed at `/Applications/Ladybird.app`) and Servo **v0.9.0** (`servo-aarch64-apple-darwin.dmg`, 111.8 MB).

Both work: one command renders a local `file://` page or `http://` URL, runs JavaScript, waits, and writes a PNG. No automation protocol needed.

- **Ladybird**
  ```sh
  /Applications/Ladybird.app/Contents/MacOS/Ladybird \
    --headless=screenshot --screenshot-path out.png \
    --window-width 1280 --window-height 800 \
    --temporary-profile file:///path/to/index.html
  ```
  - `--headless[=screenshot|layout-tree|text|manual|terminal]`; screenshot is the default mode.
  - `--screenshot-delay <seconds>` defaults to 1 second, so every shot costs ~1s minimum. It waits a fixed time rather than waiting for rendering to settle.
  - `--temporary-profile` keeps the user's profile untouched.
  - Installed app: 225 MB (`Hub` 15 MB, plus WebContent/Compositor/etc. helpers). Alpha; macOS arm64 and Linux only (no Intel Mac or Windows yet).
  - Exit 0; prints a couple of harmless IPC log lines while shutting down.
- **Servo**
  ```sh
  /Volumes/Servo/Servo.app/Contents/MacOS/servoshell \
    --headless --output out.png --window-size 1280x800 --exit \
    --temporary-storage file:///path/to/index.html
  ```
  - `--headless`, `--output <path>`, `--exit`, `--temporary-storage`, `--window-size WxH`, `--device-pixel-ratio`.
  - Waits for a stable rendered image, then exits (no fixed delay).
  - App: 262 MB (`servoshell` binary 111 MB). Prebuilt releases for macOS arm64/x64, Linux x64/aarch64, Windows + nightly builds. `--webdriver` is available if richer control (DOM eval, selectors) is needed later.
  - Stderr has noisy GL warnings (`UNSUPPORTED ... GLD_TEXTURE_INDEX_2D`), exit 0.

### Benchmark (fixture in this folder, viewport 1280x800, 3 runs)

| Engine | Run 1 | Run 2 | Run 3 | Output PNG |
|---|---|---|---|---|
| Ladybird | 1270 ms | 1266 ms | 1260 ms | 268 KB |
| Servo | 419 ms (cold) | 168 ms | 145 ms | 873 KB |

Both render the fixture's grid, flexbox, gradient, shadow, border-radius, and JS-updated text. Side by side they are visually near-identical; text wraps one word differently because font metrics differ slightly.

## Limits to keep in mind

- Neither one-shot CLI gives console logs, DOM queries, selector waits, scrolling, or full-page capture. For that: Servo/Ladybird WebDriver, or headless Chromium.
- Neither is the user's browser. The iframe preview runs in Chrome/Safari; a screenshot from another engine can differ in layout/fonts — good enough for the model to self-correct, not pixel truth.
- Headless mode has network access by default. A design page that loads external fonts/CDN assets will fetch them unless the page is constrained.
- Both engines are still alpha/beta: modern CSS features may be missing or behind `--enable-experimental-web-platform-features` (Servo).
- Packaging cost: ~225–262 MB per engine if bundled in the container image. Optional sidecar / system dependency (with a clear "no browser available" tool error) is still the safer default, as planned.

### Chrome comparison (same machine and fixture)

| Engine | Cold | Warm | Size |
|---|---|---|---|
| Servo | 419 ms | 145–168 ms | 262 MB app (112 MB dmg) |
| chrome-headless-shell | 1371 ms | 242–246 ms | 206 MB unpacked (101 MB zip) |
| Chrome.app | 830 ms | 421–448 ms | 1.5 GB |
| Ladybird | ~1260 ms | ~1260 ms | 225 MB app |

**Verdict:** `chrome-headless-shell` is the primary screenshot engine: Blink, so it matches the preview iframe the user sees, with CDP available later. Ladybird is the second option — near-identical render and fully independent of Google. Servo is fastest but not chosen. Keep the tool optional with a clear "no browser available" error.

## Run it

```sh
cd prototypes/screenshot-spike
cargo run --release -- compare                    # both engines, 3 runs
cargo run --release -- servo fixture/index.html out/shot.png 1280 800
cargo run --release -- ladybird fixture/index.html out/shot.png 1280 800
```

Binary lookup order: env `LADYBIRD_BIN` / `SERVO_BIN`, then `PATH` (`ladybird`, `servoshell`/`servo`), then the standard macOS app paths (`/Applications/...`, `/Volumes/Servo/...`).
