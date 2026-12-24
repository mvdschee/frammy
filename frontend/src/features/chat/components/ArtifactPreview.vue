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
                ref="frameEl"
                class="preview-frame"
                :src="src"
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
import type { Message } from "@/features/chat/api/chat";
import type { StreamRound } from "@/features/chat/composables/useChat";
import { parseToolCalls } from "../lib/turn";
import { t } from "@/i18n";

// The live preview half of the studio: serves the artifact's index.html in an
// opaque-origin sandboxed iframe and reloads it (cache-busted) whenever the
// assistant changes files, a turn finishes, the window regains focus, or the
// user presses reload.
const props = withDefaults(
    defineProps<{
        artifactId: string;
        title: string;
        messages: Message[];
        rounds?: StreamRound[];
        streaming?: boolean;
    }>(),
    { rounds: () => [], streaming: false },
);
const emit = defineEmits<{ close: [] }>();

const MUTATING_TOOLS = new Set(["write_file", "edit_file"]);
const RELOAD_DEBOUNCE_MS = 300;

const frameEl = ref<HTMLIFrameElement | null>(null);
const loading = ref(true);
const expanded = ref(false);
const bust = ref(Date.now());
let timer: ReturnType<typeof setTimeout> | null = null;

const src = computed(() => `/api/v1/artifacts/${props.artifactId}/preview/index.html?t=${bust.value}`);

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

function bump(): void {
    loading.value = true;
    bust.value = Math.max(Date.now(), bust.value + 1);
}

function scheduleReload(): void {
    cancelPending();
    timer = setTimeout(() => {
        timer = null;
        bump();
    }, RELOAD_DEBOUNCE_MS);
}

function reloadNow(): void {
    cancelPending();
    bump();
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

// A different artifact in the same slot loads a fresh document.
watch(
    () => props.artifactId,
    () => {
        cancelPending();
        loading.value = true;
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
    window.addEventListener("focus", scheduleReload);
    window.addEventListener("message", onMessage);
});

onUnmounted(() => {
    window.removeEventListener("focus", scheduleReload);
    window.removeEventListener("message", onMessage);
    window.removeEventListener("keydown", onKey);
    cancelPending();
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
