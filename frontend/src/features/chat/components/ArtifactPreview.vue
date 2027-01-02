<template>
    <section class="artifact-preview" :class="{ expanded }">
        <header class="preview-bar">
            <span class="preview-title">{{ title }}</span>
            <div class="preview-actions">
                <button
                    class="action"
                    type="button"
                    :aria-label="t('artifacts.reloadPreview')"
                    :title="t('artifacts.reloadPreview')"
                    @click="reloadNow"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M21 12a9 9 0 1 1-2.64-6.36" />
                        <path d="M21 3v6h-6" />
                    </svg>
                </button>
                <button
                    class="action"
                    type="button"
                    :aria-label="expanded ? t('artifacts.exitFullscreen') : t('artifacts.fullscreenPreview')"
                    :title="expanded ? t('artifacts.exitFullscreen') : t('artifacts.fullscreenPreview')"
                    @click="expanded = !expanded"
                >
                    <svg v-if="expanded" class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path
                            d="M8 3v3a2 2 0 0 1-2 2H3M21 8h-3a2 2 0 0 1-2-2V3M3 16h3a2 2 0 0 1 2 2v3M16 21v-3a2 2 0 0 1 2-2h3"
                        />
                    </svg>
                    <svg v-else class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path
                            d="M8 3H5a2 2 0 0 0-2 2v3M16 3h3a2 2 0 0 1 2 2v3M21 16v3a2 2 0 0 1-2 2h-3M3 16v3a2 2 0 0 0 2 2h3"
                        />
                    </svg>
                </button>
                <button
                    class="action"
                    type="button"
                    :aria-label="t('artifacts.hidePreview')"
                    :title="t('artifacts.hidePreview')"
                    @click="onClose"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <rect x="3" y="4" width="18" height="16" rx="3" />
                        <path d="M14 4v16M10 9l3 3-3 3" />
                    </svg>
                </button>
            </div>
        </header>
        <div ref="bodyEl" class="preview-body" :class="{ 'canvas-body': showCanvas }" @pointerleave="clearHover">
            <DesignCanvas
                v-if="showCanvas && canvas && baseUrl"
                :artifact-id="artifactId"
                :base-url="baseUrl"
                :bust="bust"
                :canvas="canvas"
                @loaded="loading = false"
                @pick="onPick"
            />
            <iframe
                v-else-if="frameSrc"
                ref="frameEl"
                class="preview-frame"
                :src="frameSrc"
                :title="title"
                sandbox="allow-scripts allow-forms allow-popups"
                @load="onFrameLoad"
            ></iframe>
            <div v-if="hoverStyle" class="pick-hover" :style="hoverStyle" aria-hidden="true"></div>
            <div v-if="loading" class="loading" role="status">
                <span class="spinner" aria-hidden="true"></span>
                <span>{{ t("artifacts.previewLoading") }}</span>
            </div>
        </div>
    </section>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
    getPreviewCanvas,
    mintPreviewToken,
    revokePreviewToken,
    type ArtifactKind,
    type CanvasDocument,
} from "@/features/artifacts/api/artifacts";
import type { Message } from "@/features/chat/api/chat";
import { useChat, type StreamRound } from "@/features/chat/composables/useChat";
import DesignCanvas from "./DesignCanvas.vue";
import { parseToolCalls } from "../lib/turn";
import {
    cleanDesignRef,
    cleanPickRect,
    mapFrameRect,
    pickRectStyle,
    type DesignReference,
    type PickRect,
} from "../lib/designRef";
import { t } from "@/i18n";

// The live preview half of the studio: serves the artifact's index.html in an
// opaque-origin sandboxed iframe and reloads it (cache-busted) when the
// assistant changes files, when a tab or page is returned to, or when the
// user presses reload. A design system loads the stitched studio document
// (`__studio.html`): the backend renders every manifest card into one page
// with its own section nav, so the panel keeps a single iframe and each
// shared stylesheet/script is fetched once. A design with a usable
// `canvas.json` loads its artboards as a pannable/zoomable canvas
// (`DesignCanvas.vue`) using the reserved `__canvas.json` document; designs
// without one keep the single index.html frame. Switching between the chat
// and preview views keeps the loaded frames alive, so only a real file change
// (or leaving the page/tab) reloads them. A reload restores the scroll offset
// of the single preview frame and the canvas keeps its own camera in
// `DesignCanvas.vue`, so the user returns to the place they left.
const props = withDefaults(
    defineProps<{
        artifactId: string;
        title: string;
        messages: Message[];
        rounds?: StreamRound[];
        streaming?: boolean;
        active?: boolean;
        kind?: ArtifactKind | null;
    }>(),
    { rounds: () => [], streaming: false, active: true, kind: null },
);
const emit = defineEmits<{ close: [] }>();
const { setDesignRef } = useChat();

const MUTATING_TOOLS = new Set(["write_file", "edit_file", "bash"]);
const RELOAD_DEBOUNCE_MS = 300;
// Finished tool calls each trigger a mid-turn reload, and a reload fetches the
// page plus every asset against the preview route's shared asset-tier budget
// (100 requests a minute). Mid-turn reloads wait at least this long after the
// previous load so a burst of tool calls (bash included, which may not have
// touched any file) cannot exhaust it; the end-of-turn reload ignores the
// grace so the final state always loads.
const MID_TURN_RELOAD_GRACE_MS = 20000;
const SCROLL_STORAGE_PREFIX = "frammy.preview.scroll.";
const SCROLL_SAVE_DEBOUNCE_MS = 150;

const frameEl = ref<HTMLIFrameElement | null>(null);
const bodyEl = ref<HTMLDivElement | null>(null);
const baseUrl = ref<string | null>(null);
const canvas = ref<CanvasDocument | null>(null);
const loading = ref(true);
const expanded = ref(false);
const bust = ref(Date.now());
const hoverRect = ref<PickRect | null>(null);
const hoverStyle = computed(() => pickRectStyle(hoverRect.value));
let timer: ReturnType<typeof setTimeout> | null = null;
let mintedId: string | null = null;
let operations: Promise<void> = Promise.resolve();
let opQueued = false;
let mounted = false;
// The mutating tool-call signature the currently loaded frames were built
// from; a different signature means the files changed since.
let loadedMutations = "";
let lastLoadAt = 0;
let pendingScroll: { id: string; x: number; y: number } | null = null;
let scrollTimer: ReturnType<typeof setTimeout> | null = null;

const showCanvas = computed(
    () => (props.kind ?? "design") === "design" && canvas.value !== null && baseUrl.value !== null,
);
// Design pages support element picking (the normal select mode); the stitched
// design-system studio page does not map elements to a single source file.
const selectable = computed(() => (props.kind ?? "design") === "design");

const frameSrc = computed(() => {
    if (!baseUrl.value) return null;
    if (props.kind === "design_system") return `${baseUrl.value}__studio.html?t=${bust.value}&scroll=1`;
    if (canvas.value) return null;
    return `${baseUrl.value}index.html?t=${bust.value}&scroll=1`;
});

// The preview frame is opaque-origin, so its scroll offset travels through the
// preview route's bridge script; it is stored per artifact and restored on the
// frame's next load, so reloading or leaving and returning lands where the
// user was reading.
function scrollKey(id: string): string {
    return `${SCROLL_STORAGE_PREFIX}${id}`;
}

function readScroll(id: string): { x: number; y: number } {
    let raw: string | null = null;
    try {
        raw = sessionStorage.getItem(scrollKey(id));
    } catch {
        return { x: 0, y: 0 };
    }
    if (!raw) return { x: 0, y: 0 };
    try {
        const value = JSON.parse(raw) as Partial<{ x: number; y: number }>;
        return {
            x: typeof value.x === "number" && Number.isFinite(value.x) ? Math.max(0, value.x) : 0,
            y: typeof value.y === "number" && Number.isFinite(value.y) ? Math.max(0, value.y) : 0,
        };
    } catch {
        return { x: 0, y: 0 };
    }
}

function writeScroll(id: string, x: number, y: number): void {
    try {
        sessionStorage.setItem(scrollKey(id), JSON.stringify({ x, y }));
    } catch {
        // Private mode or quota: restoring the offset is best effort.
    }
}

function flushScrollSave(): void {
    if (scrollTimer !== null) {
        clearTimeout(scrollTimer);
        scrollTimer = null;
    }
    if (!pendingScroll) return;
    writeScroll(pendingScroll.id, pendingScroll.x, pendingScroll.y);
    pendingScroll = null;
}

function queueScrollSave(id: string, x: number, y: number): void {
    pendingScroll = { id, x: Math.max(0, x), y: Math.max(0, y) };
    if (scrollTimer !== null) return;
    scrollTimer = setTimeout(flushScrollSave, SCROLL_SAVE_DEBOUNCE_MS);
}

function onFrameLoad(): void {
    loading.value = false;
    const frame = frameEl.value;
    if (!frame?.contentWindow) return;
    hoverRect.value = null;
    postPickMode();
    const position = readScroll(props.artifactId);
    if (position.x <= 0 && position.y <= 0) return;
    frame.contentWindow.postMessage({ type: "frammy:preview-restore-scroll", x: position.x, y: position.y }, "*");
}

function postPickMode(): void {
    const frame = frameEl.value;
    if (!frame?.contentWindow) return;
    frame.contentWindow.postMessage({ type: "frammy:pick-mode", active: selectable.value && !showCanvas.value }, "*");
}

function clearHover(): void {
    hoverRect.value = null;
}

function onPick(reference: DesignReference): void {
    hoverRect.value = null;
    setDesignRef(reference);
}

// A stable key for every completed file-mutating tool call. Persisted history
// has only completed calls, so it counts directly — except for ids still on a
// live round: the assistant's row is persisted before its tools run, so an
// in-flight call must come from the live stream's finished list instead. The
// same call id stays the same when a live round settles into persisted
// history, so it counts once instead of reloading again when the stream
// commits.
function mutationIds(): string {
    const ids: string[] = [];
    const seen = new Set<string>();
    const add = (id: string): void => {
        if (seen.has(id)) return;
        seen.add(id);
        ids.push(id);
    };
    const liveIds = new Set<string>();
    for (const round of props.rounds) {
        for (const call of round.toolCalls) liveIds.add(call.id);
    }
    for (const message of props.messages) {
        for (const call of parseToolCalls(message.tool_calls_json)) {
            if (MUTATING_TOOLS.has(call.name) && !liveIds.has(call.id)) add(call.id);
        }
    }
    for (const round of props.rounds) {
        for (const call of round.toolCalls) {
            if (MUTATING_TOOLS.has(call.name) && round.finishedToolCalls.includes(call.id)) add(call.id);
        }
    }
    return ids.join("|");
}

function hasPendingMutations(): boolean {
    return mutationIds() !== loadedMutations;
}

function cancelPending(): void {
    if (timer !== null) {
        clearTimeout(timer);
        timer = null;
    }
}

// Loading needs the component mounted and the browser tab visible. The panel's
// own visibility (`props.active`) does not unload the preview: swapping between
// chat and preview or collapsing the panel keeps the frames alive so returning
// to them does not flash a reload.
function canLoad(): boolean {
    return mounted && document.visibilityState === "visible";
}

function enqueue(op: () => Promise<void>): void {
    operations = operations.then(op).catch(() => undefined);
}

async function revoke(id: string): Promise<void> {
    try {
        await revokePreviewToken(id);
    } catch {
        // Best effort: the token also expires shortly anyway.
    }
}

// All mint/revoke work is serialized so a revoke queued by hiding/switching
// always lands after an in-flight mint; otherwise a late mint could re-arm the
// token after the revoke deleted it.
function scheduleSync(): void {
    if (opQueued) return;
    opQueued = true;
    enqueue(async () => {
        opQueued = false;
        await syncToken();
    });
}

// The preview iframe authenticates with the short-lived token in the URL
// path, so relative assets inherit it; mint a fresh one right before each
// load, and revoke it when the tab hides or the preview unmounts.
async function syncToken(): Promise<void> {
    if (!canLoad()) {
        baseUrl.value = null;
        canvas.value = null;
        loading.value = true;
        if (mintedId !== null) {
            const id = mintedId;
            mintedId = null;
            await revoke(id);
        }
        return;
    }

    const desired = props.artifactId;
    if (mintedId !== null && mintedId !== desired) {
        const old = mintedId;
        mintedId = null;
        await revoke(old);
    }

    loadedMutations = mutationIds();
    lastLoadAt = Date.now();
    loading.value = true;
    let token = "";
    try {
        token = await mintPreviewToken(desired);
        mintedId = desired;
    } catch {
        loading.value = false;
        return;
    }
    // A tab hide/switch queued behind this op will revoke and clear the base URL.
    if (!canLoad() || props.artifactId !== desired) return;

    const base = `/api/v1/artifacts/${desired}/preview/${encodeURIComponent(token)}/`;
    const nextBust = Math.max(Date.now(), bust.value + 1);
    // undefined keeps the current canvas on a failed fetch, so a transient
    // error never swaps a design's canvas for its fallback page; null means
    // the design has no usable canvas.json and falls back to index.html.
    let nextCanvas: CanvasDocument | null | undefined;
    try {
        nextCanvas = props.kind === "design_system" ? null : await getPreviewCanvas(desired, token, nextBust);
    } catch {
        nextCanvas = undefined;
    }
    if (!canLoad() || props.artifactId !== desired) return;
    bust.value = nextBust;
    if (nextCanvas !== undefined) canvas.value = nextCanvas;
    baseUrl.value = base;
}

function scheduleReload(): void {
    cancelPending();
    timer = setTimeout(() => {
        timer = null;
        scheduleSync();
    }, RELOAD_DEBOUNCE_MS);
}

function reloadNow(): void {
    cancelPending();
    scheduleSync();
}

function onVisibility(): void {
    if (document.visibilityState === "hidden") {
        clearHover();
        cancelPending();
        scheduleSync();
    } else {
        scheduleReload();
    }
}

function onClose(): void {
    expanded.value = false;
    emit("close");
}

function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape" && expanded.value) expanded.value = false;
}

watch(expanded, (open) => {
    hoverRect.value = null;
    if (open) window.addEventListener("keydown", onKey);
    else window.removeEventListener("keydown", onKey);
});

watch(mutationIds, () => {
    if (!hasPendingMutations() || !props.active) return;
    if (Date.now() - lastLoadAt < MID_TURN_RELOAD_GRACE_MS) return;
    scheduleReload();
});

// A finished turn settles persisted history and files; reload only when the
// files actually changed since the last load, so a plain text reply leaves the
// preview alone.
watch(
    () => props.streaming,
    (now, was) => {
        if (was && !now && hasPendingMutations() && props.active) scheduleReload();
    },
);

// A different artifact in the same slot revokes the old token and loads a
// fresh document.
watch(
    () => props.artifactId,
    () => {
        cancelPending();
        clearHover();
        baseUrl.value = null;
        canvas.value = null;
        loading.value = true;
        scheduleSync();
    },
);

// The artifact lookup that carries the kind can land after the first token
// sync; a design system then switches from index.html to the stitched studio
// document. A null kind behaves like a plain design, so only a real change
// re-syncs.
watch(
    () => props.kind,
    (kind, was) => {
        if ((kind ?? "design") === (was ?? "design")) return;
        clearHover();
        cancelPending();
        scheduleSync();
    },
);

watch([selectable, showCanvas], () => {
    clearHover();
    postPickMode();
});

watch(
    () => props.bust,
    () => {
        clearHover();
    },
);

// Showing the panel again picks up changes made while it was hidden once,
// instead of reloading on every chat/preview swap.
watch(
    () => props.active,
    (active) => {
        if (active && hasPendingMutations()) scheduleReload();
    },
);

// Message-capable shell for the Phase 5 studio bridge: only messages whose
// source is our own iframe are accepted. The opaque origin reports
// `event.origin` as "null", so the source is the check. The preview bridge's
// scroll reports and select-mode hover/pick messages also arrive here.
function onMessage(event: MessageEvent): void {
    if (event.source !== frameEl.value?.contentWindow) return;
    const data = event.data as {
        type?: string;
        x?: unknown;
        y?: unknown;
        rect?: unknown;
        selector?: unknown;
        text?: unknown;
    } | null;
    if (!data || typeof data !== "object") return;
    if (data.type === "frammy:preview-scroll" && typeof data.x === "number" && typeof data.y === "number") {
        queueScrollSave(props.artifactId, data.x, data.y);
        return;
    }
    if (!selectable.value) return;
    if (data.type === "frammy:pick-hover") {
        const rect = data.rect === null ? null : cleanPickRect(data.rect);
        const frame = frameEl.value;
        hoverRect.value = rect && frame ? mapFrameRect(frame, bodyEl.value, rect) : null;
        return;
    }
    if (data.type === "frammy:pick-select") {
        hoverRect.value = null;
        const reference = cleanDesignRef({
            file: "/artifact/index.html",
            selector: data.selector,
            text: data.text,
        });
        if (reference) setDesignRef(reference);
    }
}

onMounted(() => {
    mounted = true;
    window.addEventListener("message", onMessage);
    window.addEventListener("resize", clearHover);
    document.addEventListener("visibilitychange", onVisibility);
    scheduleSync();
});

onUnmounted(() => {
    mounted = false;
    window.removeEventListener("message", onMessage);
    window.removeEventListener("resize", clearHover);
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("keydown", onKey);
    cancelPending();
    flushScrollSave();
    enqueue(async () => {
        if (mintedId !== null) {
            const id = mintedId;
            mintedId = null;
            await revoke(id);
        }
    });
});
</script>

<style lang="scss" scoped>
.artifact-preview {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    height: 100%;
    background: var(--bg);

    &.expanded {
        position: fixed;
        inset: 0;
        z-index: 90;
        width: auto;
        height: auto;
    }
}

.preview-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-shrink: 0;
    padding: 0.5rem 0.6rem 0.5rem 0.85rem;
    border-bottom: 1px solid var(--border);
    background: var(--raised);

    .preview-title {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 0.85rem;
        font-weight: 600;
    }

    .preview-actions {
        display: flex;
        align-items: center;
        gap: 0.15rem;
        flex-shrink: 0;
    }
}

.action {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 2rem;
    height: 2rem;
    border: none;
    border-radius: 0.4rem;
    background: none;
    color: var(--muted);
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    .icon {
        width: 1rem;
        height: 1rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

// Mobile: the fixed drawer toggle floats at the top-left, so the bar clears it
// like the chat topbar and the file preview bar.
@media all and (max-width: variables.$m) {
    .artifact-preview:not(.expanded) .preview-bar {
        min-height: calc(4.25rem + env(safe-area-inset-top, 0px));
        padding: calc(0.75rem + env(safe-area-inset-top, 0px)) calc(0.6rem + env(safe-area-inset-right, 0px)) 0.75rem
            calc(4.25rem + env(safe-area-inset-left, 0px));
    }
}

.preview-body {
    position: relative;
    flex: 1;
    min-height: 0;
    background: #fff;

    &.canvas-body {
        background: var(--bg);
    }
}

.preview-frame {
    display: block;
    width: 100%;
    height: 100%;
    border: none;
    background: #fff;
}

.pick-hover {
    position: absolute;
    z-index: 1;
    box-sizing: border-box;
    border: 1px solid var(--accent);
    pointer-events: none;
}

.loading {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.6rem;
    background: color-mix(in srgb, var(--bg) 82%, transparent);
    color: var(--muted);
    font-size: 0.85rem;
    pointer-events: none;
}

.spinner {
    width: 1.4rem;
    height: 1.4rem;
    border: 2px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
}

@keyframes spin {
    to {
        transform: rotate(360deg);
    }
}

@media (prefers-reduced-motion: reduce) {
    .spinner {
        animation: none;
    }
}
</style>
