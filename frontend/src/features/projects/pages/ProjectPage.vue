<template>
    <main class="project-page">
        <div class="page-inner">
            <p v-if="notFound" class="failed" role="alert">
                <span>{{ t("projects.notFound") }}</span>
                <router-link to="/projects">{{ t("projects.backToLibrary") }}</router-link>
            </p>
            <p v-else-if="!project" class="loading">{{ t("page.loading") }}</p>
            <template v-else>
                <nav class="crumbs" :aria-label="t('projects.breadcrumb')">
                    <router-link to="/projects">{{ t("projects.libraryTitle") }}</router-link>
                    <span class="sep">/</span>
                    <span>{{ project.title }}</span>
                </nav>

                <div class="project-head">
                    <div class="head-main">
                        <form v-if="titleEditing" class="title-edit" @submit.prevent="submitTitle">
                            <input
                                ref="titleInput"
                                v-model="titleDraft"
                                :placeholder="project.title"
                                :aria-label="t('projects.rename')"
                                @keyup.escape="titleEditing = false"
                                @blur="submitTitle"
                            />
                        </form>
                        <h1 v-else class="title" @click="startTitleEdit">{{ project.title }}</h1>
                        <form v-if="descEditing" class="desc-edit" @submit.prevent="submitDescription">
                            <input
                                ref="descInput"
                                v-model="descDraft"
                                :placeholder="t('projects.descriptionPlaceholder')"
                                :aria-label="t('projects.description')"
                                @keyup.escape="descEditing = false"
                                @blur="submitDescription"
                            />
                        </form>
                        <p v-else class="description" :class="{ muted: !project.description }" @click="startDescEdit">
                            {{ project.description || t("projects.addDescription") }}
                        </p>
                    </div>
                    <div class="menu-wrap">
                        <button
                            class="menu"
                            :aria-label="t('projects.menu')"
                            :aria-expanded="menuOpen"
                            @click.stop="menuOpen = !menuOpen"
                        >
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <circle cx="5" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                <circle cx="12" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                <circle cx="19" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                            </svg>
                        </button>
                        <div v-if="menuOpen" class="popup" @click.stop @keydown.escape.stop="menuOpen = false">
                            <button class="danger" @click="askDelete">
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path
                                        d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2m3 0v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6h14zM10 11v6M14 11v6"
                                    />
                                </svg>
                                {{ t("projects.remove") }}
                            </button>
                        </div>
                    </div>
                </div>

                <div class="project-layout">
                    <div class="main-col">
                        <Composer :busy="stream.active || sending" allow-artifact @send="onSend" />
                        <div class="under-row">
                            <p class="disclaimer">{{ t("chat.disclaimer") }}</p>
                            <span class="model-readout">
                                <span class="model">{{ model || t("settings.modelPlaceholder") }}</span>
                                <span v-if="model" class="effort">{{ effort || "—" }}</span>
                            </span>
                        </div>
                        <StatusNote :message="sendError ? t(sendError) : null" />

                        <section class="recents">
                            <h2>{{ t("projects.recents") }}</h2>
                            <p v-if="recentChats.length === 0" class="empty">{{ t("projects.noRecents") }}</p>
                            <ul v-else>
                                <li v-for="row in recentChats" :key="row.chat.id">
                                    <button class="recent" @click="openChat(row.chat.id)">
                                        <span
                                            v-if="row.chat.artifact_id"
                                            class="chat-mark"
                                            :title="t('artifacts.linkedChat')"
                                        >
                                            <svg
                                                v-if="row.artifact?.kind === 'design_system'"
                                                class="icon"
                                                viewBox="0 0 24 24"
                                                aria-hidden="true"
                                            >
                                                <path
                                                    d="M12 21a9 9 0 1 1 9-9c0 2-1.5 3.2-3 3.2h-1.6a1.9 1.9 0 0 0-1.4 3.1c.3.4.5.8.5 1.2 0 .8-.7 1.5-1.5 1.5z"
                                                />
                                                <circle
                                                    cx="7.5"
                                                    cy="10.5"
                                                    r="0.55"
                                                    style="fill: currentColor; stroke: none"
                                                />
                                                <circle
                                                    cx="12"
                                                    cy="7.5"
                                                    r="0.55"
                                                    style="fill: currentColor; stroke: none"
                                                />
                                                <circle
                                                    cx="16.5"
                                                    cy="10.5"
                                                    r="0.55"
                                                    style="fill: currentColor; stroke: none"
                                                />
                                            </svg>
                                            <svg v-else class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <rect x="3" y="3" width="18" height="18" rx="3" />
                                                <path d="M3 9h18M9 21V9" />
                                            </svg>
                                        </span>
                                        <span
                                            v-else-if="row.chat.private"
                                            class="chat-mark private-mark"
                                            :title="t('chat.private')"
                                        >
                                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <path d="M12 2v20" />
                                                <path d="M3.3 7l17.4 10" />
                                                <path d="M20.7 7L3.3 17" />
                                            </svg>
                                        </span>
                                        <span v-else class="chat-mark" aria-hidden="true">
                                            <span class="dot"></span>
                                        </span>
                                        <span v-if="row.artifact" class="recent-thumb" aria-hidden="true">
                                            <ArtifactThumbnail :artifact-id="row.artifact.id">
                                                <span class="thumb-placeholder">
                                                    <svg class="icon" viewBox="0 0 24 24">
                                                        <rect x="3" y="3" width="18" height="18" rx="3" />
                                                        <path d="M3 9h18M9 21V9" />
                                                    </svg>
                                                </span>
                                            </ArtifactThumbnail>
                                        </span>
                                        <span class="recent-main">
                                            <span class="recent-title">{{ row.chat.title || row.chat.model }}</span>
                                            <span v-if="row.artifact" class="recent-artifact">
                                                {{ t(kindLabel[row.artifact.kind]) }} · {{ row.artifact.title }}
                                            </span>
                                        </span>
                                        <span class="recent-date">{{ formatDate(row.chat.updated_at, lang) }}</span>
                                    </button>
                                </li>
                            </ul>
                        </section>
                    </div>

                    <aside class="side-col">
                        <section class="panel-card">
                            <header class="panel-head">
                                <h2>{{ t("projects.instructions") }}</h2>
                                <button
                                    class="panel-toggle"
                                    :aria-expanded="instructionOpen"
                                    :aria-label="t('projects.instructions')"
                                    @click="toggleInstructions"
                                >
                                    {{ instructionOpen ? "−" : "+" }}
                                </button>
                            </header>
                            <p class="panel-hint">{{ t("projects.instructionsHint") }}</p>
                            <template v-if="instructionOpen">
                                <textarea
                                    v-model="instructionDraft"
                                    rows="7"
                                    :placeholder="t('projects.instructionsPlaceholder')"
                                    :disabled="savingInstruction"
                                ></textarea>
                                <div class="panel-actions">
                                    <button
                                        class="btn btn-primary"
                                        type="button"
                                        :disabled="savingInstruction"
                                        @click="saveInstruction"
                                    >
                                        {{ savingInstruction ? t("page.saving") : t("page.saveKey") }}
                                    </button>
                                </div>
                                <StatusNote :message="instructionError ? t(instructionError) : null" />
                            </template>
                        </section>

                        <section class="panel-card">
                            <header class="panel-head">
                                <h2>{{ t("projects.files") }}</h2>
                                <button class="panel-toggle" :aria-label="t('projects.reloadFiles')" @click="loadFiles">
                                    ↻
                                </button>
                            </header>
                            <p class="panel-hint">{{ t("projects.filesHint") }}</p>
                            <div class="files-actions">
                                <button
                                    class="btn btn-secondary"
                                    type="button"
                                    :disabled="uploadingFiles"
                                    @click="pickFiles"
                                >
                                    {{ uploadingFiles ? t("projects.uploading") : t("projects.upload") }}
                                </button>
                                <input ref="fileInput" type="file" multiple hidden @change="onFilesPicked" />
                            </div>
                            <p v-if="filesError" class="failed" role="alert">{{ t("projects.filesLoadFailed") }}</p>
                            <p v-else-if="files.length === 0" class="panel-hint">{{ t("projects.filesEmpty") }}</p>
                            <ul v-else class="files">
                                <li v-for="f in files" :key="f.path">
                                    <button
                                        type="button"
                                        class="file"
                                        :title="t('chat.download')"
                                        @click="downloadFile(f.path)"
                                    >
                                        <span class="file-name">{{ f.path }}</span>
                                        <span class="file-size">{{ formatBytes(f.size) }}</span>
                                    </button>
                                </li>
                            </ul>
                        </section>
                    </aside>
                </div>
            </template>
        </div>
        <ConfirmDialog
            v-model:open="deleteOpen"
            :title="t('projects.deleteTitle').replace('{title}', project?.title ?? '')"
            :body="t('projects.deleteBody')"
            :confirm-label="t('projects.remove')"
            :cancel-label="t('page.cancel')"
            @confirm="confirmDelete"
        />
    </main>
</template>

<script lang="ts" setup>
// One project's home page: title and description, a composer that starts a
// chat filed in the project, its recent chats, and the side panel with the
// project instruction and the shared folder files.
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { t, useLang } from "@/i18n";
import { MAX_UPLOAD_BYTES, formatBytes, formatDate, toErrorKey } from "@/shared/utils";
import { toastError, toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import ConfirmDialog from "@/shared/components/ConfirmDialog.vue";
import Composer from "@/features/chat/components/Composer.vue";
import { useProjectChat } from "@/shared/composables/useProjectChat";
import ArtifactThumbnail from "@/features/artifacts/components/ArtifactThumbnail.vue";
import { listArtifacts, type ArtifactKind, type ArtifactListItem } from "@/features/artifacts/api/artifacts";
import { downloadProjectFile, listProjectFiles, uploadProjectFile, type ProjectFileEntry } from "../api/projects";
import { useProjects } from "../composables/useProjects";

const route = useRoute();
const router = useRouter();
const lang = useLang();
const { projects, refresh, save, remove } = useProjects();
const { conversations, stream, model, effort, startProjectChat, clearPendingContainer, loadConversations } =
    useProjectChat();

const projectId = computed(() => String(route.params.id ?? ""));
const project = computed(() => projects.value.find((p) => p.id === projectId.value) ?? null);
const projectChats = computed(() => conversations.value.filter((c) => c.project_id === projectId.value));

// The kind label under a recent chat's title for its linked artifact.
const kindLabel: Record<ArtifactKind, string> = {
    design: "artifacts.kindDesign",
    design_system: "artifacts.kindDesignSystem",
};

// Artifact metadata for the recents rows (kind, title); the thumbnails are
// the same stored screenshots the library cards use.
const artifacts = ref<Record<string, ArtifactListItem>>({});
const recentChats = computed(() =>
    projectChats.value.map((chat) => ({
        chat,
        artifact: chat.artifact_id ? (artifacts.value[chat.artifact_id] ?? null) : null,
    })),
);

async function loadArtifacts(): Promise<void> {
    try {
        const all = await listArtifacts();
        artifacts.value = Object.fromEntries(all.map((a) => [a.id, a]));
    } catch {
        // Chat marks fall back to the design icon; previews stay empty.
    }
}

const notFound = ref(false);
const menuOpen = ref(false);

// Title and description inline editing
const titleEditing = ref(false);
const titleDraft = ref("");
const titleInput = ref<HTMLInputElement | null>(null);
const descEditing = ref(false);
const descDraft = ref("");
const descInput = ref<HTMLInputElement | null>(null);

// Instructions editor
const instructionOpen = ref(false);
const instructionDraft = ref("");
const instructionError = ref<string | null>(null);
const savingInstruction = ref(false);

// Shared folder files
const files = ref<ProjectFileEntry[]>([]);
const filesError = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const uploadingFiles = ref(false);

// Composer state
const sending = ref(false);
const sendError = ref<string | null>(null);

// Delete confirm
const deleteOpen = ref(false);

watch(titleEditing, () => nextTick(() => titleInput.value?.focus()));
watch(descEditing, () => nextTick(() => descInput.value?.focus()));

async function load(): Promise<void> {
    clearPendingContainer();
    notFound.value = false;
    try {
        const loaded = await refresh(projectId.value);
        instructionDraft.value = loaded.instruction ?? "";
        instructionOpen.value = Boolean(loaded.instruction);
    } catch {
        notFound.value = true;
    }
    void loadConversations().catch(() => undefined);
    void loadFiles();
    void loadArtifacts();
}

async function loadFiles(): Promise<void> {
    if (!projectId.value || !project.value) return;
    filesError.value = false;
    try {
        files.value = await listProjectFiles(projectId.value);
    } catch {
        filesError.value = true;
    }
}

function startTitleEdit(): void {
    if (!project.value) return;
    titleDraft.value = project.value.title;
    titleEditing.value = true;
}

async function submitTitle(): Promise<void> {
    if (!titleEditing.value || !project.value) return;
    titleEditing.value = false;
    const title = titleDraft.value.trim();
    if (!title || title === project.value.title) return;
    try {
        await save(project.value.id, { title });
    } catch {
        toastError("projects.renameFailed");
    }
}

function startDescEdit(): void {
    if (!project.value) return;
    descDraft.value = project.value.description ?? "";
    descEditing.value = true;
}

async function submitDescription(): Promise<void> {
    if (!descEditing.value || !project.value) return;
    descEditing.value = false;
    const description = descDraft.value.trim() || null;
    if (description === project.value.description) return;
    try {
        await save(project.value.id, { description });
    } catch {
        toastError("projects.saveFailed");
    }
}

function toggleInstructions(): void {
    instructionOpen.value = !instructionOpen.value;
    if (instructionOpen.value && project.value) {
        instructionDraft.value = project.value.instruction ?? "";
    }
}

async function saveInstruction(): Promise<void> {
    if (!project.value || savingInstruction.value) return;
    savingInstruction.value = true;
    instructionError.value = null;
    try {
        const value = instructionDraft.value.trim() || null;
        const updated = await save(project.value.id, { instruction: value });
        instructionDraft.value = updated.instruction ?? "";
        toastSuccess("settings.saved");
    } catch (e) {
        instructionError.value = toErrorKey(e, "projects.saveFailed");
    } finally {
        savingInstruction.value = false;
    }
}

function pickFiles(): void {
    fileInput.value?.click();
}

async function onFilesPicked(event: Event): Promise<void> {
    const input = event.target as HTMLInputElement;
    const picked = input.files ? Array.from(input.files) : [];
    input.value = "";
    if (picked.length === 0 || uploadingFiles.value) return;
    if (picked.some((file) => file.size > MAX_UPLOAD_BYTES)) {
        toastError("projects.uploadTooLarge");
        return;
    }
    uploadingFiles.value = true;
    try {
        for (const file of picked) {
            await uploadProjectFile(projectId.value, file);
        }
    } catch (e) {
        toastError(toErrorKey(e, "projects.uploadFailed"));
    } finally {
        uploadingFiles.value = false;
        await loadFiles();
    }
}

async function downloadFile(path: string): Promise<void> {
    try {
        await downloadProjectFile(projectId.value, path);
    } catch {
        toastError("projects.downloadFailed");
    }
}

async function onSend(content: string): Promise<void> {
    sendError.value = null;
    sending.value = true;
    try {
        const id = await startProjectChat(projectId.value, content);
        if (!id) {
            sendError.value = "chat.createFailed";
            return;
        }
        void router.push(`/chat/${id}`);
    } finally {
        sending.value = false;
    }
}

function openChat(id: string): void {
    void router.push(`/chat/${id}`);
}

function askDelete(): void {
    menuOpen.value = false;
    deleteOpen.value = true;
}

async function confirmDelete(): Promise<void> {
    const current = project.value;
    if (!current) return;
    try {
        await remove(current.id);
        await loadConversations();
        void router.push("/projects");
    } catch {
        toastError("projects.deleteFailed");
    }
}

function closeMenus(event: MouseEvent): void {
    if (!(event.target as HTMLElement).closest(".menu-wrap")) menuOpen.value = false;
}

onMounted(() => {
    document.addEventListener("click", closeMenus);
    void load();
});
onUnmounted(() => document.removeEventListener("click", closeMenus));
</script>

<style lang="scss" scoped>
.project-page {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 1.4rem 1.4rem 3rem;

    @media all and (max-width: variables.$m) {
        padding-top: calc(4.25rem + env(safe-area-inset-top, 0px));
        padding-left: calc(1rem + env(safe-area-inset-left, 0px));
        padding-right: calc(1rem + env(safe-area-inset-right, 0px));
    }
}

.page-inner {
    max-width: 64rem;
    margin: 0 auto;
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

.failed {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0.55rem 0.7rem;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    border-radius: 0.5rem;
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    color: var(--danger);
    font-size: 0.85rem;

    a {
        color: var(--hz-2);
    }
}

.loading {
    color: var(--muted);
}

.crumbs {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    color: var(--muted);
    font-size: 0.85rem;
    margin-bottom: 1.2rem;

    a {
        color: var(--muted);
        text-decoration: none;

        &:hover {
            color: var(--text);
        }
    }

    .sep {
        color: var(--border);
    }
}

.project-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.6rem;
    margin-bottom: 1.2rem;
}

.head-main {
    flex: 1;
    min-width: 0;
}

.title {
    margin: 0;
    font-family: var(--display);
    font-weight: 400;
    font-size: 2rem;
    cursor: text;
}

.title-edit input,
.desc-edit input {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    color: var(--text);
    background: var(--raised);
    border: 1px solid var(--accent);
    border-radius: 0.45rem;
    outline: none;
}

.title-edit input {
    font-family: var(--display);
    font-size: 2rem;
    padding: 0 0.3rem;
}

.desc-edit input {
    padding: 0.35rem 0.5rem;
}

.description {
    margin: 0.35rem 0 0;
    font-size: 0.95rem;
    cursor: text;
    overflow-wrap: anywhere;

    &.muted {
        color: var(--muted);
    }
}

.menu-wrap {
    position: relative;
    display: flex;
    flex-shrink: 0;

    .menu {
        display: grid;
        place-items: center;
        width: 2.2rem;
        height: 2.2rem;
        border: none;
        border-radius: 0.4rem;
        background: none;
        color: var(--muted);
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }
    }

    .popup {
        position: absolute;
        top: 100%;
        right: 0;
        z-index: 10;
        min-width: 9rem;
        background: var(--raised);
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        box-shadow: 0 4px 12px rgb(0 0 0 / 0.25);
        overflow: hidden;

        button {
            display: flex;
            align-items: center;
            gap: 0.5rem;
            width: 100%;
            text-align: left;
            padding: 0.5rem 0.7rem;
            border: none;
            background: none;
            color: var(--text);
            cursor: pointer;
            font: inherit;

            &:hover {
                background: var(--hover);
            }

            &.danger:hover {
                color: var(--danger);
            }
        }
    }
}

.project-layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 21rem;
    gap: 1.6rem;
    align-items: start;

    @media all and (max-width: variables.$l) {
        grid-template-columns: minmax(0, 1fr);
    }
}

.main-col {
    min-width: 0;
}

.under-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.8rem;
    margin-top: 0.5rem;
    color: var(--muted);
    font-size: 0.8rem;
}

.disclaimer {
    margin: 0;
}

.model-readout {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    flex-shrink: 0;

    .model {
        color: var(--text);
    }
}

.recents {
    margin-top: 1.8rem;

    h2 {
        margin: 0 0 0.6rem;
        font-family: var(--display);
        font-weight: 400;
        font-size: 1.15rem;
    }

    ul {
        list-style: none;
        margin: 0;
        padding: 0;
    }

    li {
        border-bottom: 1px solid var(--border);

        &:first-child {
            border-top: 1px solid var(--border);
        }
    }

    .recent {
        display: flex;
        align-items: center;
        gap: 0.7rem;
        width: 100%;
        padding: 0.75rem 0.35rem;
        border: none;
        background: none;
        color: var(--text);
        font: inherit;
        text-align: left;
        cursor: pointer;

        &:hover {
            background: var(--hover);
        }
    }

    // The chat's kind: artifact link first, then private, then a plain dot.
    .chat-mark {
        display: grid;
        place-items: center;
        flex-shrink: 0;
        width: 1.05rem;
        color: var(--muted);

        .icon {
            width: 0.95rem;
            height: 0.95rem;
        }

        .dot {
            width: 0.45rem;
            height: 0.45rem;
            border: 1px solid var(--muted);
            border-radius: 50%;
        }

        &.private-mark {
            color: var(--text);

            .icon {
                width: 1.1rem;
                height: 1.1rem;
                stroke-width: 2.6;
            }
        }
    }

    // The linked artifact at a glance: its stored screenshot thumb, then its
    // kind and title under the chat's title.
    .recent-thumb {
        position: relative;
        flex-shrink: 0;
        width: 4.5rem;
        aspect-ratio: 16 / 10;
        overflow: hidden;
        border: 1px solid var(--border);
        border-radius: 0.35rem;
        background: var(--bg);
    }

    .thumb-placeholder {
        position: absolute;
        inset: 0;
        display: grid;
        place-items: center;
        color: var(--muted);

        .icon {
            width: 1rem;
            height: 1rem;
        }
    }

    .recent-main {
        display: flex;
        flex-direction: column;
        gap: 0.1rem;
        flex: 1;
        min-width: 0;
    }

    .recent-title {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .recent-artifact {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--muted);
        font-size: 0.8rem;
    }

    .recent-date {
        flex-shrink: 0;
        color: var(--muted);
        font-size: 0.8rem;
    }
}

.empty {
    margin: 0;
    color: var(--muted);
    font-size: 0.9rem;
}

.side-col {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    min-width: 0;
}

.panel-card {
    padding: 0.9rem 1rem;
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--raised);
}

.panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    margin-bottom: 0.35rem;

    h2 {
        margin: 0;
        font-family: var(--display);
        font-weight: 400;
        font-size: 1.05rem;
    }
}

.panel-toggle {
    display: grid;
    place-items: center;
    width: 1.9rem;
    height: 1.9rem;
    padding: 0;
    border: none;
    border-radius: 0.4rem;
    background: none;
    color: var(--muted);
    font-size: 1rem;
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }
}

.panel-hint {
    margin: 0 0 0.6rem;
    color: var(--muted);
    font-size: 0.85rem;

    &:last-child {
        margin-bottom: 0;
    }
}

textarea {
    width: 100%;
    max-width: 100%;
    min-height: 7rem;
    resize: vertical;
    box-sizing: border-box;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    line-height: 1.5;
    padding: 0.6rem 0.7rem;
    outline: none;

    &:focus {
        border-color: var(--accent);
    }

    // 16px on phones: iOS Safari zooms the viewport on focus otherwise
    @media all and (max-width: variables.$s) {
        font-size: 1rem;
    }
}

.panel-actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 0.7rem;
}

.files-actions {
    margin-bottom: 0.6rem;
}

.files {
    list-style: none;
    margin: 0;
    padding: 0;

    li + li {
        border-top: 1px solid var(--border);
    }

    .file {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.6rem;
        width: 100%;
        padding: 0.5rem 0.1rem;
        border: none;
        background: none;
        color: var(--text);
        font: inherit;
        font-size: 0.85rem;
        text-align: left;
        cursor: pointer;

        &:hover {
            color: var(--accent);
        }
    }

    .file-name {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .file-size {
        flex-shrink: 0;
        color: var(--muted);
        font-size: 0.78rem;
    }
}
</style>
