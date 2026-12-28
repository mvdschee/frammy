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
                    :aria-label="t('chat.moveTitle')"
                    @keydown="onPanelKeydown"
                >
                    <h2 class="title">{{ t("chat.moveTitle") }}</h2>
                    <p v-if="loadFailed" class="failed" role="alert">{{ t("chat.moveLoadFailed") }}</p>
                    <div class="lists">
                        <p v-if="groups.length === 0 && projects.length === 0" class="empty">
                            {{ t("chat.moveEmpty") }}
                        </p>
                        <button
                            v-for="g in groups"
                            :key="g.id"
                            type="button"
                            class="option"
                            :disabled="busy || currentGroupId === g.id"
                            :aria-current="currentGroupId === g.id ? 'true' : undefined"
                            @click="pick({ groupId: g.id })"
                        >
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                            </svg>
                            <span class="name">{{ g.name }}</span>
                            <span class="badge" :class="{ accent: currentGroupId === g.id }">
                                <svg v-if="currentGroupId === g.id" class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="M8.5 12.5l3 3 5.5-6.5" />
                                </svg>
                                {{ currentGroupId === g.id ? t("chat.moveCurrent") : t("chat.moveGroup") }}
                            </span>
                        </button>
                        <button
                            v-for="p in projects"
                            :key="p.id"
                            type="button"
                            class="option"
                            :disabled="busy || currentProjectId === p.id"
                            :aria-current="currentProjectId === p.id ? 'true' : undefined"
                            @click="pick({ projectId: p.id })"
                        >
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                            </svg>
                            <span class="name">{{ p.title }}</span>
                            <span class="badge" :class="{ accent: currentProjectId === p.id }">
                                <svg
                                    v-if="currentProjectId === p.id"
                                    class="icon"
                                    viewBox="0 0 24 24"
                                    aria-hidden="true"
                                >
                                    <path d="M8.5 12.5l3 3 5.5-6.5" />
                                </svg>
                                {{ currentProjectId === p.id ? t("chat.moveCurrent") : t("chat.moveProject") }}
                            </span>
                        </button>
                        <button
                            type="button"
                            class="option dim"
                            :disabled="busy || isUnfiled"
                            :aria-current="isUnfiled ? 'true' : undefined"
                            @click="pick({ unfiled: true })"
                        >
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path
                                    d="M22 12h-6l-2 3h-4l-2-3H2M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"
                                />
                            </svg>
                            <span class="name">{{ t("chat.moveUnfiled") }}</span>
                        </button>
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
// Moves one chat into a group or project, or out of its container. Group and
// project are exclusive; the artifact link is untouched.
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { toastError } from "@/shared/composables/useToast";
import { useChat } from "@/features/chat/composables/useChat";
import { useGroups } from "@/features/groups/composables/useGroups";
import { useProjects } from "@/features/projects/composables/useProjects";

const open = defineModel<boolean>("open", { default: false });
const props = defineProps<{ conversationId: string | null }>();
const emit = defineEmits<{ moved: [] }>();

const { conversations, move } = useChat();
const { groups, loadGroups } = useGroups();
const { projects, loadProjects } = useProjects();

const panel = ref<HTMLElement | null>(null);
const busy = ref(false);
const loadFailed = ref(false);
let lastActive: HTMLElement | null = null;

const current = computed(() => conversations.value.find((c) => c.id === props.conversationId) ?? null);
const currentGroupId = computed(() => current.value?.group_id ?? null);
const currentProjectId = computed(() => current.value?.project_id ?? null);
const isUnfiled = computed(() => !currentGroupId.value && !currentProjectId.value);

watch(open, async (isOpen) => {
    if (isOpen) {
        lastActive = document.activeElement as HTMLElement | null;
        loadFailed.value = false;
        nextTick(() => panel.value?.focus());
        try {
            await Promise.all([loadGroups(), loadProjects()]);
        } catch {
            loadFailed.value = true;
        }
    } else {
        lastActive?.focus();
        lastActive = null;
    }
});

async function pick(target: { groupId?: string; projectId?: string; unfiled?: boolean }): Promise<void> {
    if (!props.conversationId || busy.value) return;
    busy.value = true;
    try {
        if (target.unfiled) {
            await move(props.conversationId, { groupId: null, projectId: null });
        } else {
            await move(props.conversationId, {
                groupId: target.groupId,
                projectId: target.projectId,
            });
        }
        emit("moved");
        open.value = false;
    } catch {
        toastError("chat.moveFailed");
    } finally {
        busy.value = false;
    }
}

function close(): void {
    open.value = false;
}

// Arrow keys walk the option list so the dialog works without leaving the
// keyboard; Enter (the native button activation) picks.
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
    margin: 0 0 0.7rem;
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.3rem;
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
    justify-content: space-between;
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
        gap: 0.25rem;
        padding: 0.15rem 0.5rem;
        border-radius: 999px;
        background: color-mix(in oklab, var(--muted) 14%, transparent);
        color: var(--muted);
        font-size: 0.68rem;
        font-weight: 600;
        letter-spacing: 0.03em;
        text-transform: uppercase;

        .icon {
            width: 0.8rem;
            height: 0.8rem;
            color: var(--accent);
        }

        // The container the chat already sits in
        &.accent {
            border: 1px solid color-mix(in oklab, var(--accent) 30%, transparent);
            background: color-mix(in oklab, var(--accent) 14%, transparent);
            color: var(--accent);
        }
    }

    // "No group or project": kept quiet so filed containers read first
    &.dim {
        color: var(--muted);
        opacity: 0.85;

        &:hover:not(:disabled) {
            color: var(--text);
        }
    }
}

.empty {
    margin: 0 0 0.6rem;
    color: var(--muted);
    font-size: 0.85rem;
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
