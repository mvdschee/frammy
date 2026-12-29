<template>
    <section class="trashed">
        <h3 class="block-title">{{ t("settings.trashTitle") }}</h3>
        <p class="section-hint">{{ t("settings.trashHint") }}</p>

        <template v-if="chats.length || artifacts.length || memories.length">
            <template v-if="chats.length">
                <p class="status-title">{{ t("settings.trashChatsGroup") }}</p>
                <ul class="rows">
                    <li v-for="chat in chats" :key="chat.id">
                        <span class="row-copy">
                            <span class="row-title">{{ chat.title ?? t("settings.untitledChat") }}</span>
                            <span class="row-meta">
                                {{ t("settings.trashDeletedAt").replace("{date}", formatTime(chat.deleted_at)) }}
                            </span>
                        </span>
                        <button class="restore" @click="restoreChat(chat)">
                            {{ t("settings.trashRestore") }}
                        </button>
                    </li>
                </ul>
            </template>

            <template v-if="artifacts.length">
                <p class="status-title">{{ t("settings.trashArtifactsGroup") }}</p>
                <ul class="rows">
                    <li v-for="artifact in artifacts" :key="artifact.id">
                        <span class="row-copy">
                            <span class="row-title">{{ artifact.title }}</span>
                            <span class="row-meta">
                                {{ t("settings.trashDeletedAt").replace("{date}", formatTime(artifact.deleted_at)) }}
                            </span>
                        </span>
                        <button class="restore" @click="restoreArtifact(artifact)">
                            {{ t("settings.trashRestore") }}
                        </button>
                    </li>
                </ul>
            </template>

            <template v-if="memories.length">
                <p class="status-title">{{ t("settings.trashMemoriesGroup") }}</p>
                <ul class="rows">
                    <li v-for="memory in memories" :key="memory.path">
                        <span class="row-copy">
                            <span class="row-title">{{ memory.path }}</span>
                            <span class="row-meta">
                                {{ t("settings.trashDeletedAt").replace("{date}", formatTime(memory.deleted_at)) }}
                            </span>
                        </span>
                        <button class="restore" @click="restoreMemoryFile(memory)">
                            {{ t("settings.trashRestore") }}
                        </button>
                    </li>
                </ul>
            </template>
        </template>
        <p v-else class="hint">{{ t("settings.trashEmpty") }}</p>
    </section>
</template>

<script lang="ts" setup>
// The account's trash: soft-deleted chats and artifacts and trashed memory
// files, each with a restore button, kept server-side for 24 hours (the
// purge job). Status-glance pattern like the compaction runs: a failed fetch
// reads as empty rather than an error.
import { onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { formatDateTime } from "@/shared/utils";
import { toastError, toastSuccess } from "@/shared/composables/useToast";
import { useChat } from "@/features/chat/composables/useChat";
import { listTrashedConversations, restoreConversations } from "@/features/chat/api/chat";
import type { TrashedConversation } from "@/features/chat/api/chat";
import { listTrashedArtifacts, restoreArtifacts } from "@/features/artifacts/api/artifacts";
import type { TrashedArtifact } from "@/features/artifacts/api/artifacts";
import { listTrashedMemories, restoreMemory } from "@/features/personality/api/memories";
import type { TrashedMemoryDto } from "@/features/personality/api/memories";

const chats = ref<TrashedConversation[]>([]);
const artifacts = ref<TrashedArtifact[]>([]);
const memories = ref<TrashedMemoryDto[]>([]);

onMounted(() => {
    void listTrashedConversations()
        .then((trashed) => (chats.value = trashed))
        .catch(() => (chats.value = []));
    void listTrashedArtifacts()
        .then((trashed) => (artifacts.value = trashed))
        .catch(() => (artifacts.value = []));
    void listTrashedMemories()
        .then((trashed) => (memories.value = trashed))
        .catch(() => (memories.value = []));
});

const language = useLang();
function formatTime(iso: string): string {
    return formatDateTime(iso, language.value);
}

async function restoreChat(chat: TrashedConversation): Promise<void> {
    try {
        await restoreConversations([chat.id]);
        chats.value = chats.value.filter((c) => c.id !== chat.id);
        // The restored chat re-enters the module-level sidebar state.
        await useChat().loadConversations();
        toastSuccess("settings.trashRestored");
    } catch {
        toastError("settings.trashRestoreFailed");
    }
}

async function restoreArtifact(artifact: TrashedArtifact): Promise<void> {
    try {
        await restoreArtifacts([artifact.id]);
        artifacts.value = artifacts.value.filter((a) => a.id !== artifact.id);
        toastSuccess("settings.trashRestored");
    } catch {
        // A stale undo (already purged) reads as not found server-side.
        toastError("settings.trashRestoreFailed");
    }
}

async function restoreMemoryFile(memory: TrashedMemoryDto): Promise<void> {
    try {
        await restoreMemory(memory.path);
        memories.value = memories.value.filter((m) => m.path !== memory.path);
        toastSuccess("settings.trashRestored");
    } catch {
        // A live file at the path blocks the restore server-side.
        toastError("settings.trashRestoreFailed");
    }
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.section-hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.4rem;
}

.status-title {
    font-size: 0.9rem;
    color: var(--text);
    margin: 0.8rem 0 0;
}

.rows {
    list-style: none;
    margin: 0.2rem 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;

    li {
        display: flex;
        align-items: center;
        gap: 1rem;
        padding: 0.35rem 0;
        font-size: 0.85rem;
        border-bottom: 1px solid var(--border);

        &:last-child {
            border-bottom: none;
        }
    }

    .row-copy {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 0.1rem;
    }

    .row-title {
        color: var(--text);
        overflow-wrap: anywhere;
    }

    .row-meta {
        color: var(--muted);
    }

    .restore {
        flex-shrink: 0;
        padding: 0.35rem 0.7rem;
        border: 1px solid var(--border);
        border-radius: 0.4rem;
        background: none;
        color: var(--text);
        font: inherit;
        font-size: 0.8rem;
        font-weight: 600;
        cursor: pointer;

        &:hover {
            background: var(--hover);
        }

        // Comfortable target under fingers
        @media (pointer: coarse) {
            padding: 0.6rem 0.9rem;
        }
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
}
</style>
