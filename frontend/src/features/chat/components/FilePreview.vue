<template>
    <div class="file-preview" :class="{ expanded }">
        <header class="preview-bar">
            <span class="preview-title">{{ name }}</span>
            <div class="preview-actions">
                <button
                    class="action"
                    type="button"
                    :aria-label="t('chat.filePreviewReload')"
                    :title="t('chat.filePreviewReload')"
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
                    :aria-label="t('chat.fileCardPreviewClose')"
                    :title="t('chat.fileCardPreviewClose')"
                    @click="onClose"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M18 6 6 18M6 6l12 12" />
                    </svg>
                </button>
            </div>
        </header>
        <div class="preview-body">
            <iframe
                v-if="frameSrc"
                class="preview-frame"
                :src="frameSrc"
                :title="name"
                sandbox="allow-scripts allow-forms allow-popups"
                @load="loading = false"
            ></iframe>
            <div v-if="error" class="loading" role="alert">
                <svg class="warn" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M12 3 2.5 19.5h19Z" />
                    <path d="M12 10v4M12 17.2v.05" />
                </svg>
                <span>{{ t("chat.filePreviewError") }}</span>
            </div>
            <div v-else-if="loading" class="loading" role="status">
                <span class="spinner" aria-hidden="true"></span>
                <span>{{ t("chat.filePreviewLoading") }}</span>
            </div>
        </div>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { mintWorkspacePreviewToken, revokeWorkspacePreviewToken } from "../api/chat";
import { t } from "@/i18n";

// One shared workspace file (HTML/SVG) opened in the chat page's studio side
// panel: serves the file in an opaque-origin sandboxed iframe, authenticating
// the page and its relative assets with the short-lived preview token in the
// URL path. The token is minted per load and revoked when the preview closes,
// the tab hides, or the component unmounts.
const props = defineProps<{ conversationId: string; path: string }>();
const emit = defineEmits<{ close: [] }>();

const frameSrc = ref<string | null>(null);
const loading = ref(true);
const error = ref(false);
const expanded = ref(false);
const bust = ref(Date.now());
let operations: Promise<void> = Promise.resolve();

// Fullscreen covers the page like the artifact preview; Escape leaves it.
function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape" && expanded.value) expanded.value = false;
}
watch(expanded, (open) => {
    if (open) window.addEventListener("keydown", onKey);
    else window.removeEventListener("keydown", onKey);
});

function onClose(): void {
    expanded.value = false;
    emit("close");
}

const name = computed(() => props.path.split("/").pop() ?? props.path);
const encodedPath = computed(() => props.path.split("/").map(encodeURIComponent).join("/"));

// All mint/revoke work is serialized so a revoke queued by hiding or closing
// always lands after an in-flight mint; otherwise a late mint could re-arm
// the token after the revoke deleted it.
function enqueue(op: () => Promise<void>): void {
    operations = operations.then(op).catch(() => undefined);
}

async function revoke(): Promise<void> {
    try {
        await revokeWorkspacePreviewToken(props.conversationId);
    } catch {
        // Best effort: the token also expires shortly anyway.
    }
}

async function load(): Promise<void> {
    error.value = false;
    loading.value = true;
    let token = "";
    try {
        token = await mintWorkspacePreviewToken(props.conversationId);
    } catch {
        loading.value = false;
        error.value = true;
        frameSrc.value = null;
        return;
    }
    // A close/hide queued behind this op will revoke and clear the frame.
    if (document.visibilityState === "hidden") return;
    bust.value = Math.max(Date.now(), bust.value + 1);
    const url = `/api/v1/conversations/${props.conversationId}/preview/${encodeURIComponent(token)}/${encodedPath.value}?t=${bust.value}`;
    // The sandboxed iframe is opaque-origin, so a failed load (file deleted
    // since open) reads as a blank frame: probe the URL from the parent first
    // and show the error state instead.
    try {
        const res = await fetch(url);
        if (!res.ok) throw new Error(String(res.status));
    } catch {
        loading.value = false;
        error.value = true;
        return;
    }
    if (document.visibilityState === "hidden") return;
    frameSrc.value = url;
}

function reloadNow(): void {
    enqueue(load);
}

function onVisibility(): void {
    if (document.visibilityState === "hidden") {
        frameSrc.value = null;
        loading.value = true;
        enqueue(revoke);
    } else {
        enqueue(load);
    }
}

onMounted(() => {
    document.addEventListener("visibilitychange", onVisibility);
    enqueue(load);
});

onUnmounted(() => {
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("keydown", onKey);
    enqueue(revoke);
});
</script>

<style lang="scss" scoped>
.file-preview {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
    background: var(--bg);

    &.expanded {
        position: fixed;
        inset: 0;
        z-index: 90;
        flex: none;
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
    padding: 0.4rem 0.5rem 0.4rem 0.8rem;
    border-bottom: 1px solid var(--border, #383547);
    background: var(--raised, #2a2734);

    .preview-title {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 0.85rem;
        font-weight: 600;
        color: var(--text, #efeeea);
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
    color: var(--muted, rgba(255, 255, 255, 0.65));
    cursor: pointer;

    &:hover {
        background: var(--hover, rgba(255, 255, 255, 0.08));
        color: var(--text, #efeeea);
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

// Mobile: the fixed drawer toggle floats at the top-left, so the title row
// clears it the same way the chat topbar does: same band height, content
// centered on the toggle's row.
@media all and (max-width: variables.$m) {
    .file-preview:not(.expanded) .preview-bar {
        align-items: center;
        min-height: calc(4.25rem + env(safe-area-inset-top, 0px));
        padding: calc(0.75rem + env(safe-area-inset-top, 0px)) calc(0.5rem + env(safe-area-inset-right, 0px)) 0.75rem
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
    background: color-mix(in srgb, var(--bg, #1b1922) 82%, transparent);
    color: var(--muted, rgba(255, 255, 255, 0.65));
    font-size: 0.85rem;
    pointer-events: none;

    .warn {
        width: 1.6rem;
        height: 1.6rem;
        fill: none;
        stroke: var(--muted, rgba(255, 255, 255, 0.65));
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

.spinner {
    width: 1.4rem;
    height: 1.4rem;
    border: 2px solid var(--border, #383547);
    border-top-color: var(--accent, #7ab8ff);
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
