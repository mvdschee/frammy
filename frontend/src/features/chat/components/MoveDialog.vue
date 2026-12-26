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
                >
                    <h2 class="title">{{ t("chat.moveTitle") }}</h2>
                    <p v-if="loadFailed" class="failed" role="alert">{{ t("chat.moveLoadFailed") }}</p>
                    <div class="lists">
                        <section v-if="groups.length > 0" class="group">
                            <h3>{{ t("groups.sectionTitle") }}</h3>
                            <button
                                v-for="g in groups"
                                :key="g.id"
                                type="button"
                                class="option"
                                :disabled="busy || currentGroupId === g.id"
                                :aria-current="currentGroupId === g.id ? 'true' : undefined"
                                @click="pick({ groupId: g.id })"
                            >
                                <span class="name">{{ g.name }}</span>
                                <span v-if="currentGroupId === g.id" class="mark">{{ t("chat.moveCurrent") }}</span>
                            </button>
                        </section>
                        <section v-if="projects.length > 0" class="group">
                            <h3>{{ t("projects.sectionTitle") }}</h3>
                            <button
                                v-for="p in projects"
                                :key="p.id"
                                type="button"
                                class="option"
                                :disabled="busy || currentProjectId === p.id"
                                :aria-current="currentProjectId === p.id ? 'true' : undefined"
                                @click="pick({ projectId: p.id })"
                            >
                                <span class="name">{{ p.title }}</span>
                                <span v-if="currentProjectId === p.id" class="mark">{{ t("chat.moveCurrent") }}</span>
                            </button>
                        </section>
                        <p v-if="groups.length === 0 && projects.length === 0" class="empty">
                            {{ t("chat.moveEmpty") }}
                        </p>
                        <button
                            type="button"
                            class="option clear"
                            :disabled="busy || isUnfiled"
                            @click="pick({ unfiled: true })"
                        >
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
    overflow-y: auto;
}

.group {
    margin-bottom: 0.9rem;

    h3 {
        margin: 0 0 0.3rem;
        color: var(--muted);
        font-size: 0.78rem;
        font-weight: 600;
        text-transform: uppercase;
        letter-spacing: 0.04em;
    }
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

    &:hover:not(:disabled) {
        background: var(--hover);
    }

    &:disabled {
        color: var(--muted);
        cursor: default;
    }

    .name {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .mark {
        flex-shrink: 0;
        color: var(--muted);
        font-size: 0.78rem;
    }
}

.clear {
    border-top: 1px solid var(--border);
    border-radius: 0;

    &.option {
        margin-top: 0.2rem;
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

@media (prefers-reduced-motion: reduce) {
    .modal-enter-active,
    .modal-leave-active {
        transition: none;
    }
}
</style>
