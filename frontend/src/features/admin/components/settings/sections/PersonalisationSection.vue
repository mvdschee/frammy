<template>
    <div class="personalisation">
        <h3 class="block-title">{{ t("settings.personalisation") }}</h3>
        <p class="hint">{{ t("settings.personalisationHint") }}</p>

        <template v-if="!reviewing">
            <textarea
                v-model="draft"
                class="editor"
                rows="7"
                :placeholder="t('settings.instructionPlaceholder')"
            ></textarea>
            <div class="actions">
                <button class="save" type="button" :disabled="busy" @click="save">
                    {{ t("page.saveKey") }}
                </button>
                <button class="gather" type="button" :disabled="busy" @click="gather">
                    {{ busy && !saving ? t("settings.gathering") : t("settings.gather") }}
                </button>
                <span v-if="saved" class="saved" role="status">{{ t("settings.saved") }}</span>
            </div>
        </template>

        <template v-else>
            <p class="hint">{{ t("settings.reviewing") }}</p>
            <LineDiff ref="diff" :rows="rows" />
            <div class="actions">
                <button class="apply" type="button" :disabled="busy" @click="apply">
                    {{ t("settings.apply") }}
                </button>
                <button class="cancel" type="button" :disabled="busy" @click="backToEdit">
                    {{ t("settings.backToEdit") }}
                </button>
            </div>
        </template>

        <p v-if="error" role="alert" class="error">{{ t(error) }}</p>

        <details class="memories" :open="memories.length > 0">
            <summary>{{ t("settings.memories") }} ({{ memories.length }})</summary>
            <p class="hint">{{ t("settings.memoriesHint") }}</p>

            <div v-if="groups.length" class="groups">
                <section v-for="group in groups" :key="group.name" class="group">
                    <h4 class="group-name">{{ group.label }}</h4>
                    <ul class="list">
                        <li v-for="file in group.files" :key="file.path">
                            <button
                                class="open"
                                type="button"
                                :class="{ editing: editingPath === file.path }"
                                @click="openMemory(file)"
                            >
                                {{ file.path }}
                            </button>
                            <button
                                class="remove"
                                type="button"
                                :aria-label="t('settings.memoryRemove')"
                                :disabled="busy"
                                @click="removeMemory(file.path)"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="M18 6L6 18M6 6l12 12" />
                                </svg>
                            </button>
                        </li>
                    </ul>
                </section>
            </div>
            <p v-else class="hint">{{ t("settings.memoriesEmpty") }}</p>

            <div v-if="editingPath" class="editor-area">
                <p class="editing-path">{{ editingPath }}</p>
                <textarea
                    v-model="editContent"
                    class="editor mono"
                    rows="9"
                    :aria-label="t('settings.memoryEditor')"
                ></textarea>
                <div class="actions">
                    <button class="save" type="button" :disabled="busy" @click="saveMemoryFile">
                        {{ t("page.saveKey") }}
                    </button>
                    <button class="cancel" type="button" :disabled="busy" @click="closeMemory">
                        {{ t("settings.memoryClose") }}
                    </button>
                    <span v-if="memorySaved" class="saved" role="status">{{ t("settings.saved") }}</span>
                </div>
            </div>

            <form class="add" @submit.prevent="addMemory">
                <input
                    v-model="newPath"
                    type="text"
                    :placeholder="t('settings.memoryNamePlaceholder')"
                    :aria-label="t('settings.memoryAdd')"
                />
                <button class="save small" type="submit" :disabled="busy || !newPath.trim()">
                    {{ t("settings.memoryAdd") }}
                </button>
            </form>
        </details>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { ApiError } from "@/shared/utils";
import { applyUserSettings, saveSystemInstruction, systemInstruction } from "@/shared/config/settings";
import LineDiff from "@/shared/components/LineDiff.vue";
import { applyInstruction, gatherInstruction } from "@/features/admin/api/instruction";
import type { DiffRowDto } from "@/features/admin/api/instruction";
import { deleteMemory, listMemories, saveMemory } from "@/features/admin/api/memories";
import type { MemoryFileDto } from "@/features/admin/api/memories";

// The personalisation section: a personal instruction every chat runs on,
// plus the account's memory files — a markdown tree the chat agent writes
// through its save_memory tool and the user edits here, Claude-style.
// Gather asks the model for an instruction revision built from the memory
// files, shows it as a line diff, and Apply stores the composed result.
const draft = ref("");
const reviewing = ref(false);
const rows = ref<DiffRowDto[]>([]);
const diff = ref<InstanceType<typeof LineDiff> | null>(null);

const busy = ref(false);
// Errors are i18n keys, rendered through t() — the section error pattern.
const error = ref<string | null>(null);
// Whether the last write succeeded; a legible word, cleared on the next edit.
const saved = ref(false);
const saving = ref(false);

watch(draft, () => {
    saved.value = false;
});

const memories = ref<MemoryFileDto[]>([]);
// The memory file currently open for editing, plus its draft content.
const editingPath = ref<string | null>(null);
const editContent = ref("");
const memorySaved = ref(false);
const newPath = ref("");

// Files grouped by their top-level folder (people/, projects/, …), root
// files first.
const groups = computed(() => {
    const byFolder = new Map<string, MemoryFileDto[]>();
    for (const file of memories.value) {
        const folder = file.path.includes("/") ? file.path.split("/")[0] : "";
        const list = byFolder.get(folder) ?? [];
        list.push(file);
        byFolder.set(folder, list);
    }
    return [...byFolder.entries()]
        .sort(([a], [b]) => (a === "" ? -1 : b === "" ? 1 : a.localeCompare(b)))
        .map(([folder, files]) => ({
            name: folder,
            label: folder || t("settings.memoriesRoot"),
            files: files.sort((a, b) => a.path.localeCompare(b.path)),
        }));
});

onMounted(() => {
    draft.value = systemInstruction();
    void loadMemories();
});

async function loadMemories(): Promise<void> {
    try {
        memories.value = await listMemories();
    } catch {
        // A failed list must not block the editor; writes retry on use.
    }
}

function mapError(e: unknown, fallback: string): void {
    error.value = e instanceof ApiError && e.status === 429 ? "settings.tooManyRequests" : fallback;
}

// Persists the instruction as typed.
async function save(): Promise<void> {
    busy.value = true;
    saving.value = true;
    error.value = null;
    try {
        await saveSystemInstruction(draft.value);
        saved.value = true;
    } catch (e) {
        mapError(e, "settings.saveFailed");
    } finally {
        busy.value = false;
        saving.value = false;
    }
}

// Gathering saves the draft first, so the diff is against what is on screen.
async function gather(): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
        await saveSystemInstruction(draft.value);
        saved.value = false;
        const result = await gatherInstruction();
        rows.value = result.rows;
        reviewing.value = true;
    } catch (e) {
        mapError(e, "settings.gatherFailed");
    } finally {
        busy.value = false;
    }
}

// Applies the composed proposal: stores the instruction and syncs the
// shared settings document.
async function apply(): Promise<void> {
    if (!diff.value) return;
    busy.value = true;
    error.value = null;
    try {
        const payload = diff.value.compose();
        const server = await applyInstruction(payload);
        applyUserSettings(server);
        draft.value = server.system_instruction ?? "";
        reviewing.value = false;
    } catch (e) {
        mapError(e, "settings.applyFailed");
    } finally {
        busy.value = false;
    }
}

function backToEdit(): void {
    reviewing.value = false;
    rows.value = [];
    error.value = null;
}

function openMemory(file: MemoryFileDto): void {
    editingPath.value = file.path;
    editContent.value = file.content;
    memorySaved.value = false;
}

watch(editContent, () => {
    memorySaved.value = false;
});

function closeMemory(): void {
    editingPath.value = null;
    editContent.value = "";
}

async function saveMemoryFile(): Promise<void> {
    if (!editingPath.value) return;
    busy.value = true;
    error.value = null;
    try {
        const file = await saveMemory(editingPath.value, editContent.value);
        memories.value = memories.value
            .filter((memory) => memory.path !== file.path)
            .concat(file)
            .sort((a, b) => a.path.localeCompare(b.path));
        memorySaved.value = true;
    } catch (e) {
        mapError(e, "settings.memorySaveFailed");
    } finally {
        busy.value = false;
    }
}

async function removeMemory(path: string): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
        await deleteMemory(path);
        memories.value = memories.value.filter((memory) => memory.path !== path);
        if (editingPath.value === path) closeMemory();
    } catch (e) {
        mapError(e, "settings.memoryDeleteFailed");
    } finally {
        busy.value = false;
    }
}

// A new memory from a name the user typed; the server validates the path
// and replies with the created file.
async function addMemory(): Promise<void> {
    const path = newPath.value.trim();
    if (!path) return;
    busy.value = true;
    error.value = null;
    try {
        const file = await saveMemory(path, "");
        memories.value = memories.value
            .filter((memory) => memory.path !== file.path)
            .concat(file)
            .sort((a, b) => a.path.localeCompare(b.path));
        newPath.value = "";
        openMemory(file);
    } catch (e) {
        mapError(e, "settings.memoryAddFailed");
    } finally {
        busy.value = false;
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

.hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.8rem;
}

.editor {
    width: 100%;
    max-width: 100%;
    min-height: 9rem;
    resize: vertical;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    line-height: 1.5;
    padding: 0.6rem 0.7rem;
    outline: none;

    &.mono {
        font-family: var(--font-mono);
        font-size: 0.8rem;
    }

    &:focus {
        border-color: var(--accent);
    }

    // 16px on phones: iOS Safari zooms the viewport on focus otherwise
    @media all and (max-width: variables.$s) {
        font-size: 1rem;
    }
}

.actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 0.8rem;
}

.save {
    background: var(--text);
    color: var(--bg);
    border: none;
    border-radius: 0.4rem;
    padding: 0.4rem 0.9rem;
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;

    &.small {
        padding: 0.3rem 0.7rem;
    }

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.gather,
.apply {
    background: var(--accent);
    color: var(--bg);
    border: none;
    border-radius: 999px;
    padding: 0.4rem 1rem;
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.saved {
    color: var(--muted);
    font-size: 0.85rem;
}

.cancel {
    background: none;
    border: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.85rem;
    cursor: pointer;
    padding: 0 0.4rem;
}

.error {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0.6rem 0 0;
}

.memories {
    margin-top: 1.4rem;
    border-top: 1px solid var(--border);
    padding-top: 0.8rem;

    summary {
        color: var(--muted);
        font-size: 0.9rem;
        cursor: pointer;
        user-select: none;

        &:hover {
            color: var(--text);
        }
    }

    .groups {
        margin-top: 0.6rem;
    }

    .group-name {
        color: var(--muted);
        font: inherit;
        font-size: 0.75rem;
        font-weight: 600;
        text-transform: uppercase;
        letter-spacing: 0.04em;
        margin: 0.8rem 0 0.2rem;
    }

    .list {
        list-style: none;
        margin: 0;
        padding: 0;

        li {
            display: flex;
            align-items: center;
            gap: 0.4rem;
            border-bottom: 1px solid var(--border);
            font-size: 0.85rem;

            &:last-child {
                border-bottom: none;
            }
        }
    }

    .open {
        flex: 1;
        min-width: 0;
        text-align: left;
        background: none;
        border: none;
        color: var(--text);
        font: inherit;
        font-size: 0.85rem;
        cursor: pointer;
        padding: 0.45rem 0.2rem;
        overflow-wrap: anywhere;

        &:hover {
            color: var(--accent);
        }

        &.editing {
            color: var(--accent);
            font-weight: 600;
        }
    }

    .editing-path {
        color: var(--muted);
        font-family: var(--font-mono);
        font-size: 0.75rem;
        margin: 0.6rem 0 0.3rem;
    }

    .editor-area {
        margin-top: 0.6rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        padding: 0.6rem;
        background: var(--raised);
    }

    .add {
        display: flex;
        gap: 0.5rem;
        margin-top: 0.8rem;

        input {
            flex: 1;
            min-width: 0;
            background: var(--bg);
            border: 1px solid var(--border);
            color: var(--text);
            padding: 0.35rem 0.55rem;
            font: inherit;
            font-size: 0.9rem;
            outline: none;

            &:focus {
                border-color: var(--accent);
            }

            // 16px on phones: iOS Safari zooms the viewport on focus otherwise
            @media all and (max-width: variables.$s) {
                font-size: 1rem;
            }
        }
    }

    .remove {
        display: grid;
        place-items: center;
        width: 1.6rem;
        height: 1.6rem;
        flex-shrink: 0;
        border: none;
        border-radius: 0.35rem;
        background: none;
        color: var(--muted);
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--danger);
        }

        .icon {
            width: 0.8rem;
            height: 0.8rem;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
        }
    }
}
</style>
