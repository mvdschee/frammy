# Design runtime spike

Question: can the exported Design pages (`*.dc.html` + `_runtime/`) run inside the preview iframe the design studio spec (`04-designs.md`) describes?

Throwaway prototype. Run it, test the interactions in the iframe, delete it when the answer is settled.

## What is in the export

- `canvas.json` — artboards, positions, titles.
- artboard files (`*.dc.html`) — each is a `<x-dc>` template plus a `<script type="text/x-dc" data-dc-script>` logic block (`class Component extends DCLogic`).
- `_runtime/` — `react.js` (React 18.3.1), `react-dom.js`, `support.js` (minified, generated from `dc-runtime`). The HTML loads them with relative `./_runtime/*.js` paths.

The runtime compiles the template to React elements (`{{expr}}` interpolation, `<sc-for>`, `<sc-if>`, `<dc-import>`), instantiates the logic class, and mounts it with `ReactDOM.createRoot`. The spike host discovers artboards from `canvas.json` (or falls back to listing `.dc.html` files), so no export names live in the repo.

## Run

Put an export in a local, git-ignored folder and point `DESIGN_DIR` at it. Start the spike server from the repo root:

```sh
DESIGN_DIR=<export-folder> node prototypes/design-runtime-spike/server.mjs
# http://127.0.0.1:8766/
```

`CSP_MODE=off|strict|spec` selects the preview Content-Security-Policy (`spec` is the default, matching the 04 design spec plus `'unsafe-eval'` — see findings). `DESIGN_DIR=...` picks the export folder. `PORT=...` changes the port.

`RUNTIME=preact` replaces the export's `_runtime/react.js` and `react-dom.js` with `preact-shim.js` (see framework findings).

## Findings — 2026-12-23, macOS, Chrome (agent-browser)

### Runtime works inside the spec iframe

- Both artboards boot under `/preview/<file>`, render the template, and update state on interaction.
- Tested: add/remove item, search, language toggle, theme toggle, and queue controls on the two artboards.
- These artboards have no dedicated Play control — the interactive controls are the buttons already present in the design.
- Works with `sandbox="allow-scripts allow-forms allow-popups"` (no `allow-same-origin`). The parent cannot read `contentDocument` (opaque origin). The runtime's `window.parent.postMessage` calls (`__dc_booted`, `__dc_design_mode`) are harmless; nothing listens for them.
- Relative `./_runtime/*.js` paths resolve under the preview path (`/preview/_runtime/...`), so no root-relative path problem for this export.

### CSP needs two things the spec does not mention yet

- **`script-src 'unsafe-eval'` is required.** The runtime compiles the logic script with `new Function` (`Lo` in `support.js`). Without it the console logs `[dc-runtime] logic class eval FAILED — the template renders with props only`; the static template still renders but all computed values and interactions are dead (`CSP_MODE=strict` reproduces this).
- **`style-src 'unsafe-inline'` is required.** The templates use inline `style=""` attributes and an inline `<style>` block. Without it the page renders unstyled.
- Working header (`spec` mode):

   `default-src 'none'; script-src 'self' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data: blob:; media-src 'self' data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'`

- `'self'` resolved same-origin subresources in Chrome despite the sandboxed opaque origin. Re-check Safari/Firefox before shipping; if it differs, use the explicit preview origin in the CSP or loosen to `data:`/`blob:` for scripts.
- **Google Fonts are blocked** by `style-src 'self'` (the export only has `<link href="https://fonts.googleapis.com/...">`; no request is made under the header). The page falls back to system fonts and works. Decide allowlist vs stripping external links vs local fonts (already an open question in the spec).
- `connect-src 'none'` is fine for these; no `fetch`, all assets relative.

Suggested spec delta: the preview CSP sentence ("plus self/data/blob for img/style/script/font") should explicitly allow `'unsafe-eval'` (script) and `'unsafe-inline'` (style) if `.dc.html` exports are supported.

### Framework: React is tied to this runtime; Preact is the only drop-in

`support.js` reads `window.React` and `window.ReactDOM` and uses a small React surface:
`createElement`, `Fragment`, `Component` (class state, error boundaries), `createContext`, `forwardRef`, `isValidElement`, `memo`; hooks `useState`, `useEffect`, `useMemo`; and from ReactDOM `createRoot` (falls back to legacy `render`) plus `flushSync`.

- **Vue / Svelte / Solid / Lit are not drop-in.** The runtime is generated, minified, and tied to React's class-component + element model. Running these exports on another framework means reimplementing `dc-runtime` (the export does not include its source; outside notes also say not to reimplement it). Not worth it.
- **React (as bundled in the export) is the safe default.** Zero work: the export already ships `react.js` + `react-dom.js` (142 KB) and its HTML loads them. Keeping them avoids any semantic mismatch.
- **Preact 11 + `preact/compat` works** as a drop-in. `preact-shim.src.js` maps the whole compat namespace to `window.React` and `{render, flushSync}` to `window.ReactDOM`; it is 25 KB minified (`preact-shim.js`) vs 142 KB. Both artboards render and interact with no console errors. Caveats: Preact compat has no `createRoot` here, so the runtime uses the legacy `render` fallback, and it reports itself as React 19 while the runtime was built against React 18.3.1. Subtle edge cases could still differ on other designs (portals, error boundaries, flush timing). Only worth it if bundle size becomes a concern.
- **For Frammy's own v1 artifacts, no framework is needed at all.** `04-designs.md` defines plain `index.html` + assets served in a sandboxed iframe; React only exists because of the Design `.dc.html` export format. If we support that format, serve its `_runtime/` as-is (relative paths already work).

Reproduce the Preact variant:

```sh
RUNTIME=preact node prototypes/design-runtime-spike/server.mjs
```

`preact-shim.js` is built from `preact-shim.src.js` with Preact 11.3.0:

```sh
npm i preact@11
bun build preact-shim.src.js --format=iife --outfile=preact-shim.js --minify
```

### Props / design-tool check (v2) — from a larger export

The larger export is a newer runtime (`support.js` at the project root) plus a full design system:

- Props are self-described in each page's `data-props` JSON. Editor types seen: `color`, `boolean` (small export) and `enum`, `range`, `boolean` (larger export), with `default`, `options`/`min`/`max`/`step`/`unit`, `section`, `tsType`.
- The runtime passes them as root props (`this.props.<name>`) and exposes live overrides: `window.__dcSetProps(window.__dcRootName(), overrides)`. Tested live: overrides switched the theme and kept the in-memory state.
- In an iframe the runtime posts `__dc_booted` to the parent with `{rootName, propsMeta, preview}` (plus `__dc_render_errors`). Tested under the sandbox: `event.origin === "null"`, `event.source === iframe.contentWindow`; verify by `source`.
- Gap: the runtime only handles `__dc_theme` and `__dc_probe` messages from the parent. `__dcSetProps` must be called inside the frame, so a tiny bridge script injected by the preview route (listen for a studio message, call `__dcSetProps`) completes the loop. `script-src 'self'` allows it; postMessage is not CSP-restricted.
- The larger export also has tokens (`tokens/`, `styles.css`), a design-system bundle (`ds/<namespace>/components/bundle.js` + `bundle.css`, used via `x-import component-from-global-scope="<Namespace>.X"`), guideline pages, multiple `.dc.html` pages, and `image-slot.js` + sidecar state. Its folder layout works as-is under the preview route (relative paths).
- Newer runtime loading: this `support.js` fetches React/ReactDOM/Babel from unpkg by default and honours `window.__resources[url]` as a local override; the export includes `_runtime/react.js`, `react-dom.js`, `babel.min.js`. Under our CSP the CDN is blocked, so preview serving must inject `__resources` pointing at the local copies, and preload React before page scripts (otherwise the design-system bundle fails with `reading 'createElement'`).

Verdict: **v2 props need no rework of the 04-designs architecture.**

- Artifact folder already holds pages + components + tokens + sidecar files; relative paths work.
- Preview route + sandboxed opaque-origin iframe is already the right shape; postMessage works and `allow-scripts` is already in the sandbox.
- Props metadata/overrides stay out of model-owned files: store overrides per artifact (DB column/table or hidden sidecar later), render a controls panel in `ArtifactPreview`, inject the bridge. Schema/API/UI additions are additive, not a rewrite.
- Props work without React for plain HTML artifacts (bridge can set CSS variables/data attributes from a small manifest); `.dc.html` exports call `__dcSetProps`.
- Cheap forward-compatibility now: keep the preview a served route (not `srcdoc`/blob), keep script-enabled sandbox, treat `ArtifactPreview` as a message peer, and leave room for the preview route to inject a same-origin bridge/resource map. Note props are per page/artboard, so a props panel follows the active page.

### Not covered by this spike

- Chrome only; Safari/Firefox not checked.
- Not wired into the Rust preview route, auth, or CSP header overrides from the spec.
- Screenshot tool (`render_preview`) not tested against these pages.
- External font rendering once CSP is relaxed.
- Live prop override through a sandboxed parent→iframe bridge (only direct `__dcSetProps` and the runtime→parent `__dc_booted` message were tested).
