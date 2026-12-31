<template>
    <Teleport to="body">
        <Transition name="modal">
            <div v-if="open" class="overlay" @click.self="close">
                <div
                    ref="panel"
                    class="panel"
                    role="dialog"
                    aria-modal="true"
                    tabindex="-1"
                    :aria-label="t('artifacts.linksTitle')"
                    @keydown="onPanelKeydown"
                >
                    <h2 class="title">{{ t("artifacts.linksTitle") }}</h2>
                    <p class="subject">{{ artifactTitle }}</p>
                    <p v-if="loadFailed" class="failed" role="alert">{{ t("artifacts.linksLoadFailed") }}</p>
                    <div class="lists">
                        <p v-if="!loadFailed && links.length === 0" class="empty">
                            {{ t("artifacts.linksEmpty") }}
                        </p>
                        <p v-if="!loadFailed && links.length === 0" class="empty hint">
                            {{ t("artifacts.linksEmptyHint") }}
                        </p>
                        <button
                            v-for="link in links"
                            :key="link.id"
                            type="button"
                            class="option"
                            :disabled="busy"
                            @click="unlink(link.id)"
                        >
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7" />
                                <path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" />
                            </svg>
                            <span class="name">{{ link.title }}</span>
                            <span class="badge">{{ t(kindLabel[link.kind]) }}</span>
                            <span class="unlink" :title="t('artifacts.linksUnlink')">
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="M18 6 6 18M6 6l12 12" />
                                </svg>
                            </span>
                        </button>

                        <template v-if="links.length === 0 && candidates.length > 0">
                            <p class="section">{{ t("artifacts.linksAdd") }}</p>
                            <button
                                v-for="candidate in candidates"
                                :key="candidate.id"
                                type="button"
                                class="option add"
                                :disabled="busy"
                                @click="link(candidate.id)"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="M12 5v14M5 12h14" />
                                </svg>
                                <span class="name">{{ candidate.title }}</span>
                                <span class="badge">{{ t(kindLabel[candidate.kind]) }}</span>
                            </button>
                        </template>
                        <p v-else-if="links.length > 0" class="empty">
                            {{ t("artifacts.linksSingle") }}
                        </p>
                        <p v-else-if="!loadFailed && artifacts.length > 1" class="empty">
                            {{ t("artifacts.linksAddEmpty") }}
                        </p>
                    </div>
                    <div class="actions">
                        <button type="button" class="cancel" @click="close">{{ t("page.cancel") }}</button>
                    </div>
                </div>
            </div>
        </Transition>
    </Teleport>
</template>

<script lang="ts" setup>
// Manages one artifact's outgoing links: the live linked artifact with
// unlink buttons, plus an "Add link" picker over all other owned artifacts.
// Links are generic (any kind to any kind, no self-links) and an artifact
// carries at most one: the server refuses a second link with a conflict,
// so the picker only shows while the artifact has none.
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { toastError } from "@/shared/composables/useToast";
import {
    addArtifactLink,
    listArtifactLinks,
    listArtifacts,
    removeArtifactLink,
    type ArtifactKind,
    type ArtifactLinkTarget,
} from "@/features/artifacts/api/artifacts";

const open = defineModel<boolean>("open", { default: false });
const props = defineProps<{ artifactId: string | null; artifactTitle: string }>();
const emit = defineEmits<{ changed: [] }>();

const kindLabel: Record<ArtifactKind, string> = {
    design: "artifacts.kindDesign",
    design_system: "artifacts.kindDesignSystem",
};

const panel = ref<HTMLElement | null>(null);
const busy = ref(false);
const loadFailed = ref(false);
const links = ref<ArtifactLinkTarget[]>([]);
const artifacts = ref<ArtifactLinkTarget[]>([]);
let lastActive: HTMLElement | null = null;

// Everything owned except this artifact and the ones already linked.
const candidates = computed(() => {
    if (!props.artifactId) return [];
    const linked = new Set(links.value.map((l) => l.id));
    return artifacts.value.filter((a) => a.id !== props.artifactId && !linked.has(a.id));
});

watch(open, async (isOpen) => {
    if (isOpen) {
        lastActive = document.activeElement as HTMLElement | null;
        loadFailed.value = false;
        nextTick(() => panel.value?.focus());
        try {
            const [targets, owned] = await Promise.all([listArtifactLinks(props.artifactId ?? ""), listArtifacts()]);
            if (!open.value) return;
            links.value = targets;
            artifacts.value = owned.map(({ id, title, kind }) => ({ id, title, kind }));
        } catch {
            loadFailed.value = true;
        }
    } else {
        lastActive?.focus();
        lastActive = null;
    }
});

async function link(toId: string): Promise<void> {
    if (!props.artifactId || busy.value) return;
    busy.value = true;
    try {
        await addArtifactLink(props.artifactId, toId);
        links.value = await listArtifactLinks(props.artifactId);
        emit("changed");
    } catch {
        toastError("artifacts.linkAddFailed");
    } finally {
        busy.value = false;
    }
}

async function unlink(toId: string): Promise<void> {
    if (!props.artifactId || busy.value) return;
    busy.value = true;
    try {
        await removeArtifactLink(props.artifactId, toId);
        links.value = links.value.filter((l) => l.id !== toId);
        emit("changed");
    } catch {
        toastError("artifacts.linkUnlinkFailed");
    } finally {
        busy.value = false;
    }
}

function close(): void {
    open.value = false;
}

// Arrow keys walk the option list so the dialog works without leaving the
// keyboard; Enter (the native button activation) picks or unlinks.
function onPanelKeydown(event: KeyboardEvent): void {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const options = Array.from(panel.value?.querySelectorAll<HTMLButtonElement>(".option:not(:disabled)") ?? []);
    if (options.length === 0) return;
    event.preventDefault();
    const index = options.indexOf(document.activeElement as HTMLButtonElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    const next =
        index === -1 ? (step === 1 ? 0 : options.length - 1) : (index + step + options.length) % options.length;
    options[next].focus();
}

function onKeydown(event: KeyboardEvent): void {
    if (open.value && event.key === "Escape") close();
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<style lang="scss" scoped>
.overlay {
    position: fixed;
    inset: 0;
    z-index: 120;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgb(0 0 0 / 0.5);
    padding: 1rem;
}

.panel {
    width: 24rem;
    max-width: 100%;
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    padding: 1.2rem 1.4rem;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 8px 32px rgb(0 0 0 / 0.35);

    &:focus {
        outline: none;
    }
}

.title {
    margin: 0 0 0.2rem;
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.3rem;
}

.subject {
    margin: 0 0 0.7rem;
    color: var(--muted);
    font-size: 0.85rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

.failed {
    margin: 0 0 0.7rem;
    color: var(--danger);
    font-size: 0.85rem;
}

.lists {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    overflow-y: auto;
}

.section {
    margin: 0.8rem 0 0.2rem;
    color: var(--muted);
    font-size: 0.72rem;
    font-weight: 600;
    letter-spacing: 0.05em;
    text-transform: uppercase;
}

.icon {
    width: 1rem;
    height: 1rem;
    flex-shrink: 0;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
}

.option {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    width: 100%;
    padding: 0.5rem 0.6rem;
    border: none;
    border-radius: 0.45rem;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition:
        background 0.12s ease,
        color 0.12s ease,
        transform 0.12s ease;

    .icon {
        color: var(--muted);
        transition: color 0.12s ease;
    }

    &:hover:not(:disabled) {
        background: var(--hover);

        .icon {
            color: var(--accent);
        }
    }

    // Press feedback: the row dips slightly while held
    &:active:not(:disabled) {
        transform: scale(0.985);
    }

    &:focus-visible {
        outline: 2px solid var(--accent);
        outline-offset: -2px;
    }

    &:disabled {
        color: var(--muted);
        cursor: default;
    }

    .name {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .badge {
        flex-shrink: 0;
        display: inline-flex;
        align-items: center;
        padding: 0.15rem 0.5rem;
        border-radius: 999px;
        background: color-mix(in oklab, var(--muted) 14%, transparent);
        color: var(--muted);
        font-size: 0.68rem;
        font-weight: 600;
        letter-spacing: 0.03em;
        text-transform: uppercase;
    }

    // The unlink affordance at the end of a linked row; it colors on hover.
    .unlink {
        flex-shrink: 0;
        display: inline-flex;
        align-items: center;
        padding: 0.15rem;
        color: var(--muted);
        border-radius: 0.3rem;

        .icon {
            width: 0.9rem;
            height: 0.9rem;
            color: inherit;
        }
    }

    &:hover:not(:disabled) .unlink {
        color: var(--danger);
    }
}

.empty {
    margin: 0 0 0.6rem;
    color: var(--muted);
    font-size: 0.85rem;

    &.hint {
        margin-top: -0.4rem;
        font-size: 0.78rem;
    }
}

.actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 1rem;

    .cancel {
        padding: 0.5rem 0.9rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        background: none;
        color: var(--text);
        font: inherit;
        font-weight: 600;
        cursor: pointer;

        &:hover {
            background: var(--hover);
        }
    }
}

.modal-enter-active,
.modal-leave-active {
    transition: opacity 0.14s ease;
}

.modal-enter-from,
.modal-leave-to {
    opacity: 0;
}

// The panel settles in from slightly below while the overlay fades
.modal-enter-active .panel {
    transition: transform 0.18s cubic-bezier(0.2, 0.7, 0.3, 1);
}

.modal-enter-from .panel {
    transform: translateY(10px) scale(0.98);
}

@media (prefers-reduced-motion: reduce) {
    .modal-enter-active,
    .modal-leave-active,
    .modal-enter-active .panel {
        transition: none;
    }
}
</style>
