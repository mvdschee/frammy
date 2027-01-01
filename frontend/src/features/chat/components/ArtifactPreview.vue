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
        <div class="preview-body">
            <iframe
                v-if="frameSrc"
                ref="frameEl"
                class="preview-frame"
                :src="frameSrc"
                :title="title"
                sandbox="allow-scripts allow-forms allow-popups"
                @load="loading = false"
            ></iframe>
            <div v-if="loading" class="loading" role="status">
                <span class="spinner" aria-hidden="true"></span>
                <span>{{ t("artifacts.previewLoading") }}</span>
            </div>
        </div>
    </section>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { mintPreviewToken, revokePreviewToken, type ArtifactKind } from "@/features/artifacts/api/artifacts";
import type { Message } from "@/features/chat/api/chat";
import type { StreamRound } from "@/features/chat/composables/useChat";
import { parseToolCalls } from "../lib/turn";
import { t } from "@/i18n";

// The live preview half of the studio: serves the artifact's index.html in an
// opaque-origin sandboxed iframe and reloads it (cache-busted) whenever the
// assistant changes files, a turn finishes, the window regains focus, or the
// user presses reload. A design system loads the stitched studio document
// (`__studio.html`): the backend renders every manifest card into one page
// with its own section nav, so the panel keeps a single iframe and each
// shared stylesheet/script is fetched once.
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

const MUTATING_TOOLS = new Set(["write_file", "edit_file"]);
const RELOAD_DEBOUNCE_MS = 300;

const frameEl = ref<HTMLIFrameElement | null>(null);
const baseUrl = ref<string | null>(null);
const loading = ref(true);
const expanded = ref(false);
const bust = ref(Date.now());
let timer: ReturnType<typeof setTimeout> | null = null;
let mintedId: string | null = null;
let operations: Promise<void> = Promise.resolve();
let opQueued = false;
let mounted = false;

const frameSrc = computed(() => {
    if (!baseUrl.value) return null;
    const file = props.kind === "design_system" ? "__studio.html" : "index.html";
    return `${baseUrl.value}${file}?t=${bust.value}`;
});

// A stable key for every file-mutating tool call seen in the persisted history
// or the active stream; any change means the files may have changed.
function mutationKeys(): string {
    const keys: string[] = [];
    for (const message of props.messages) {
        for (const call of parseToolCalls(message.tool_calls_json)) {
            if (MUTATING_TOOLS.has(call.name)) keys.push(`m:${message.id}:${call.id}`);
        }
    }
    props.rounds.forEach((round, index) => {
        let runningNamed = false;
        for (const call of round.toolCalls) {
            if (!MUTATING_TOOLS.has(call.name)) continue;
            keys.push(`r:${index}:${call.id}`);
            if (call.name === round.runningToolName) runningNamed = true;
        }
        if (round.toolRunning && round.runningToolName && MUTATING_TOOLS.has(round.runningToolName) && !runningNamed) {
            keys.push(`r:${index}:running`);
        }
    });
    return keys.join("|");
}

function cancelPending(): void {
    if (timer !== null) {
        clearTimeout(timer);
        timer = null;
    }
}

function shouldShow(): boolean {
    return mounted && props.active && document.visibilityState === "visible";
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
// load, and revoke it whenever the preview stops being shown.
async function syncToken(): Promise<void> {
    if (!shouldShow()) {
        baseUrl.value = null;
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

    loading.value = true;
    let token = "";
    try {
        token = await mintPreviewToken(desired);
        mintedId = desired;
    } catch {
        loading.value = false;
        return;
    }
    // A hide/switch queued behind this op will revoke and clear the base URL.
    if (!shouldShow() || props.artifactId !== desired) return;
    bust.value = Math.max(Date.now(), bust.value + 1);
    baseUrl.value = `/api/v1/artifacts/${desired}/preview/${encodeURIComponent(token)}/`;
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
    if (open) window.addEventListener("keydown", onKey);
    else window.removeEventListener("keydown", onKey);
});

watch(mutationKeys, (keys) => {
    if (keys) scheduleReload();
});

// Turn finished: persisted history and files are both settled.
watch(
    () => props.streaming,
    (now, was) => {
        if (was && !now) scheduleReload();
    },
);

// A different artifact in the same slot revokes the old token and loads a
// fresh document.
watch(
    () => props.artifactId,
    () => {
        cancelPending();
        baseUrl.value = null;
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
        cancelPending();
        scheduleSync();
    },
);

// Visibility changes (panel closed on wide, toggled away on narrow): hide
// revokes and clears; showing again mints and loads.
watch(
    () => props.active,
    () => {
        cancelPending();
        scheduleSync();
    },
);

// Message-capable shell for the Phase 5 studio bridge: only messages whose
// source is our own iframe are accepted. The opaque origin reports
// `event.origin` as "null", so the source is the check.
function onMessage(event: MessageEvent): void {
    if (event.source !== frameEl.value?.contentWindow) return;
    // Phase 5 handles preview booted / props metadata / render errors here;
    // unknown messages are ignored for now.
}

onMounted(() => {
    mounted = true;
    window.addEventListener("focus", scheduleReload);
    window.addEventListener("message", onMessage);
    document.addEventListener("visibilitychange", onVisibility);
    scheduleSync();
});

onUnmounted(() => {
    mounted = false;
    window.removeEventListener("focus", scheduleReload);
    window.removeEventListener("message", onMessage);
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("keydown", onKey);
    cancelPending();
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
}

.preview-frame {
    display: block;
    width: 100%;
    height: 100%;
    border: none;
    background: #fff;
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
