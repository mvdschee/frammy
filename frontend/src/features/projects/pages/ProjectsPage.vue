<template>
    <main class="projects-page">
        <div class="page-inner">
            <header class="page-header">
                <h1>{{ t("projects.libraryTitle") }}</h1>
                <button class="new-project" :disabled="creating" @click="onNewProject">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M12 5v14M5 12h14" />
                    </svg>
                    <span>{{ t("projects.new") }}</span>
                </button>
            </header>

            <p v-if="loadFailed" class="failed" role="alert">{{ t("projects.loadFailed") }}</p>
            <p v-if="!loadFailed && projects.length === 0" class="empty">{{ t("projects.empty") }}</p>

            <ul v-if="projects.length > 0" class="grid">
                <li v-for="p in projects" :key="p.id" class="card" @click="openProject(p.id)">
                    <div class="card-body">
                        <div class="card-info">
                            <form v-if="editing === p.id" class="edit" @submit.prevent="submitRename(p.id)" @click.stop>
                                <input
                                    ref="renameInput"
                                    v-model="editValue"
                                    :placeholder="p.title"
                                    :aria-label="t('projects.rename')"
                                    @keyup.escape="editing = null"
                                    @blur="submitRename(p.id)"
                                />
                            </form>
                            <template v-else>
                                <button class="card-title">{{ p.title }}</button>
                                <p v-if="p.description" class="description">{{ p.description }}</p>
                                <p class="meta">{{ formatDate(p.updated_at, lang) }}</p>
                            </template>
                        </div>
                        <div class="menu-wrap">
                            <button
                                class="menu"
                                :aria-label="t('projects.menu')"
                                :aria-expanded="menuOpen === p.id"
                                @click.stop="toggleMenu(p.id)"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <circle cx="5" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                    <circle cx="12" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                    <circle cx="19" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                </svg>
                            </button>
                            <div v-if="menuOpen === p.id" class="popup" @click.stop @keydown.escape.stop="onMenuEscape">
                                <button
                                    @click="
                                        startRename(p);
                                        menuOpen = null;
                                    "
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path d="M17 3a2.83 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z" />
                                    </svg>
                                    {{ t("projects.rename") }}
                                </button>
                                <button
                                    class="danger"
                                    @click="
                                        askDelete(p);
                                        menuOpen = null;
                                    "
                                >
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
                </li>
            </ul>
        </div>
        <ConfirmDialog
            v-model:open="deleteOpen"
            :title="t('projects.deleteTitle').replace('{title}', projectToDelete?.title ?? '')"
            :body="t('projects.deleteBody')"
            :confirm-label="t('projects.remove')"
            :cancel-label="t('page.cancel')"
            @confirm="confirmDelete"
        />
    </main>
</template>

<script lang="ts" setup>
// The projects library: one card per project. Clicking opens the project page;
// the card menu renames or deletes it (its chats stay, unfiled).
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { t, useLang } from "@/i18n";
import { formatDate } from "@/shared/utils";
import { toastError } from "@/shared/composables/useToast";
import ConfirmDialog from "@/shared/components/ConfirmDialog.vue";
import { useProjects } from "../composables/useProjects";
import type { Project } from "../api/projects";

const router = useRouter();
const lang = useLang();
const { projects, loadProjects, add, save, remove } = useProjects();

const loadFailed = ref(false);
const creating = ref(false);
const menuOpen = ref<string | null>(null);
const editing = ref<string | null>(null);
const editValue = ref("");
const renameInput = ref<HTMLInputElement | null>(null);
const deleteOpen = ref(false);
const projectToDelete = ref<Project | null>(null);

async function load(): Promise<void> {
    loadFailed.value = false;
    try {
        await loadProjects();
    } catch {
        loadFailed.value = true;
    }
}

async function onNewProject(): Promise<void> {
    if (creating.value) return;
    creating.value = true;
    try {
        const project = await add(t("projects.defaultTitle"));
        openProject(project.id);
    } catch {
        toastError("projects.createFailed");
    } finally {
        creating.value = false;
    }
}

function openProject(id: string): void {
    void router.push(`/projects/${id}`);
}

function toggleMenu(id: string): void {
    menuOpen.value = menuOpen.value === id ? null : id;
}

function onMenuEscape(event: KeyboardEvent): void {
    const wrap = (event.currentTarget as HTMLElement).closest(".menu-wrap");
    wrap?.querySelector<HTMLElement>(".menu")?.focus();
    menuOpen.value = null;
}

function startRename(project: Project): void {
    editValue.value = project.title;
    editing.value = project.id;
}

function submitRename(id: string): void {
    if (editing.value !== id) return;
    editing.value = null;
    const title = editValue.value.trim();
    if (!title) return;
    const current = projects.value.find((p) => p.id === id);
    if (current?.title === title) return;
    save(id, { title }).catch(() => toastError("projects.renameFailed"));
}

function askDelete(project: Project): void {
    projectToDelete.value = project;
    deleteOpen.value = true;
}

async function confirmDelete(): Promise<void> {
    const project = projectToDelete.value;
    projectToDelete.value = null;
    if (!project) return;
    try {
        await remove(project.id);
    } catch {
        toastError("projects.deleteFailed");
    }
}

watch(editing, () => nextTick(() => renameInput.value?.focus()));

function closeMenus(event: MouseEvent): void {
    if (!(event.target as HTMLElement).closest(".menu-wrap")) menuOpen.value = null;
}

onMounted(() => {
    document.addEventListener("click", closeMenus);
    void load();
});
onUnmounted(() => document.removeEventListener("click", closeMenus));
</script>

<style lang="scss" scoped>
.projects-page {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 2.2rem 1.4rem 3rem;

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

.page-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 1.4rem;

    h1 {
        margin: 0;
        font-family: var(--display);
        font-weight: 400;
        font-size: 2rem;
    }
}

.new-project {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0.55rem 0.9rem;
    border: none;
    border-radius: 0.5rem;
    background: var(--accent);
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;

    &:hover {
        background: color-mix(in oklab, var(--accent) 85%, black);
    }

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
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
    margin: 0 0 1rem;
    padding: 0.55rem 0.7rem;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    border-radius: 0.5rem;
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    color: var(--danger);
    font-size: 0.85rem;
}

.empty {
    color: var(--muted);
    margin: 0;
}

.grid {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(16rem, 1fr));
    gap: 1.1rem;
}

.card {
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--raised);
    transition: border-color 0.15s;
    cursor: pointer;

    &:hover {
        border-color: color-mix(in oklab, var(--accent) 55%, var(--border));
    }
}

.card-body {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.9rem 0.6rem 0.9rem 0.9rem;
}

.card-info {
    flex: 1;
    min-width: 0;
}

.card-title {
    display: block;
    max-width: 100%;
    padding: 0;
    border: none;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;

    &:hover {
        text-decoration: underline;
    }
}

.description {
    margin: 0.25rem 0 0;
    color: var(--text);
    font-size: 0.85rem;
    overflow: hidden;
    text-overflow: ellipsis;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
}

.meta {
    margin: 0.3rem 0 0;
    color: var(--muted);
    font-size: 0.8rem;
}

.edit input {
    width: 100%;
    box-sizing: border-box;
    padding: 0.3rem 0.45rem;
    border: 1px solid var(--accent);
    border-radius: 0.4rem;
    background: var(--raised);
    color: var(--text);
    font: inherit;
    outline: none;
}

.menu-wrap {
    position: relative;
    display: flex;
    flex-shrink: 0;

    .menu {
        display: grid;
        place-items: center;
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

@media (prefers-reduced-motion: reduce) {
    .card {
        transition: none;
    }
}
</style>
