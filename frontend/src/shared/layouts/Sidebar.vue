<template>
    <aside ref="sidebarEl" class="sidebar" :class="{ open, hidden, dragging }" :style="widthStyle">
        <header class="sidebar-header">
            <h1 class="brand">{{ t("app.title") }}</h1>
            <button
                class="collapse"
                :aria-label="hidden ? t('sidebar.expand') : t('sidebar.collapse')"
                :aria-expanded="!hidden"
                @click="emit('toggle-hidden')"
            >
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <rect x="3" y="4" width="18" height="16" rx="3" />
                    <path d="M9 4v16" />
                </svg>
            </button>
        </header>
        <div class="sidebar-content">
            <button class="new" @click="onNew">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M12 5v14M5 12h14" />
                </svg>
                <span>{{ t("chat.new") }}</span>
            </button>
            <button class="nav" :class="{ active: onArtifactsPage }" @click="onArtifacts">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <rect x="3" y="3" width="18" height="18" rx="3" />
                    <path d="M3 9h18M9 21V9" />
                </svg>
                <span>{{ t("artifacts.libraryTitle") }}</span>
            </button>
            <button class="nav" :class="{ active: onProjectsPage }" @click="onProjects">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                </svg>
                <span>{{ t("projects.libraryTitle") }}</span>
            </button>

            <div class="chats-header">
                <button class="header" :aria-expanded="!collapsed" @click="collapsed = !collapsed">
                    <span>{{ t("chat.chatsAndTasks") }}</span>
                    <svg class="icon chevron" :class="{ collapsed }" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M6 9l6 6 6-6" />
                    </svg>
                </button>
                <div class="menu-wrap new-wrap">
                    <button
                        class="menu"
                        :aria-label="t('chat.newContainer')"
                        aria-haspopup="menu"
                        :aria-expanded="newMenuOpen"
                        @click.stop="toggleNewMenu"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M12 5v14M5 12h14" />
                        </svg>
                    </button>
                    <div
                        v-if="newMenuOpen"
                        class="popup"
                        role="menu"
                        @click.stop
                        @keydown.escape.stop="newMenuOpen = false"
                    >
                        <button role="menuitem" @click="startCreate('group')">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                            </svg>
                            {{ t("groups.new") }}
                        </button>
                        <button role="menuitem" @click="startCreate('project')">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                            </svg>
                            {{ t("projects.new") }}
                        </button>
                    </div>
                </div>
            </div>

            <form v-if="creating" class="create-form" @submit.prevent="submitCreate">
                <input
                    ref="createInput"
                    v-model="newName"
                    :placeholder="creating === 'group' ? t('groups.namePlaceholder') : t('projects.namePlaceholder')"
                    :aria-label="creating === 'group' ? t('groups.new') : t('projects.new')"
                    @keyup.escape="creating = null"
                />
            </form>

            <!-- Bulk select bar: shown while picking chats to delete -->
            <div v-if="selecting" class="bulk-bar">
                <span class="count">{{ t("chat.selectedCount").replace("{n}", String(selected.length)) }}</span>
                <button class="bulk-danger" :disabled="selected.length === 0" @click="confirmOpen = true">
                    {{ t("chat.remove") }}
                </button>
                <button class="bulk-cancel" @click="exitSelect">{{ t("page.cancel") }}</button>
            </div>

            <!-- Empty state: nothing to list yet -->
            <p v-if="isEmpty" class="empty">{{ t("chat.noConversations") }}</p>
            <div v-show="!collapsed" class="sections">
                <section
                    v-for="section in sections"
                    :key="section.key"
                    class="chat-section"
                    :class="{ 'nested-section': section.kind !== 'unfiled' }"
                >
                    <template v-if="section.kind !== 'unfiled'">
                        <div class="section-head">
                            <button
                                class="section-toggle"
                                :aria-expanded="!isCollapsed(section.key)"
                                @click="toggleSection(section.key)"
                            >
                                <svg
                                    class="icon chevron"
                                    :class="{ collapsed: isCollapsed(section.key) }"
                                    viewBox="0 0 24 24"
                                    aria-hidden="true"
                                >
                                    <path d="M6 9l6 6 6-6" />
                                </svg>
                                <span class="section-name">{{ section.title }}</span>
                            </button>
                            <button
                                class="section-new"
                                :aria-label="t('chat.newChat')"
                                :title="t('chat.newChat')"
                                @click="newChatIn(section)"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="M12 5v14M5 12h14" />
                                </svg>
                            </button>
                            <div class="menu-wrap">
                                <button
                                    class="menu"
                                    :aria-label="
                                        section.kind === 'project' ? t('projects.sectionMenu') : t('groups.sectionMenu')
                                    "
                                    :aria-expanded="sectionMenu === section.key"
                                    @click.stop="toggleSectionMenu(section.key)"
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <circle cx="5" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                        <circle cx="12" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                        <circle cx="19" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                    </svg>
                                </button>
                                <div
                                    v-if="sectionMenu === section.key"
                                    class="popup"
                                    @click.stop
                                    @keydown.escape.stop="onSectionMenuEscape"
                                >
                                    <button v-if="section.kind === 'project'" @click="openProject(section)">
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <path
                                                d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
                                            />
                                        </svg>
                                        {{ t("projects.open") }}
                                    </button>
                                    <button @click="startSectionRename(section)">
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <path d="M17 3a2.83 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z" />
                                        </svg>
                                        {{ t("chat.rename") }}
                                    </button>
                                    <button class="danger" @click="askDeleteContainer(section)">
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <path
                                                d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2m3 0v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6h14zM10 11v6M14 11v6"
                                            />
                                        </svg>
                                        {{ t("chat.remove") }}
                                    </button>
                                </div>
                            </div>
                        </div>
                        <form
                            v-if="sectionEditing === section.key"
                            class="edit section-edit"
                            @submit.prevent="submitSectionRename(section)"
                        >
                            <input
                                v-model="sectionEditValue"
                                :placeholder="section.title"
                                :aria-label="t('chat.rename')"
                                @keyup.escape="sectionEditing = null"
                                @blur="submitSectionRename(section)"
                            />
                        </form>
                    </template>
                    <ul v-show="section.kind === 'unfiled' || !isCollapsed(section.key)">
                        <li
                            v-for="c in section.chats"
                            :key="c.id"
                            :class="{ active: c.id === activeId && !onArtifactsPage && !onProjectsPage }"
                        >
                            <!-- Rename mode: inline input replacing the title -->
                            <form v-if="editing === c.id" class="edit" @submit.prevent="submitRename(c.id)">
                                <input
                                    ref="renameInput"
                                    v-model="editValue"
                                    :placeholder="c.title || c.model"
                                    :aria-label="t('chat.rename')"
                                    @keyup.escape="editing = null"
                                    @blur="submitRename(c.id)"
                                />
                            </form>
                            <template v-else>
                                <button
                                    class="pick"
                                    :aria-pressed="selecting ? selected.includes(c.id) : undefined"
                                    @click="selecting ? toggleSelected(c.id) : onSelect(c.id)"
                                >
                                    <!-- The dot morphs into the checkbox when select mode opens;
                                         chats linked to an artifact show the artifact mark instead. -->
                                    <span
                                        v-if="c.artifact_id && !selecting"
                                        class="artifact-mark"
                                        :title="t('artifacts.linkedChat')"
                                    >
                                        <svg
                                            v-if="artifactKinds[c.artifact_id] === 'design_system'"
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
                                        v-else-if="c.private && !selecting"
                                        class="private-mark"
                                        :title="t('chat.private')"
                                    >
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <path d="M12 2v20" />
                                            <path d="M3.3 7l17.4 10" />
                                            <path d="M20.7 7L3.3 17" />
                                        </svg>
                                    </span>
                                    <span
                                        v-else
                                        class="dot"
                                        :class="{ selecting, on: selecting && selected.includes(c.id) }"
                                        aria-hidden="true"
                                    ></span>
                                    <span class="title">{{ c.title || c.model }}</span>
                                </button>
                                <div v-if="!selecting" class="menu-wrap">
                                    <button
                                        class="menu"
                                        :aria-label="t('chat.menu')"
                                        :aria-expanded="menuOpen === c.id"
                                        @click.stop="toggleMenu(c.id)"
                                    >
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <circle cx="5" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                            <circle cx="12" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                            <circle cx="19" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                        </svg>
                                    </button>
                                    <div
                                        v-if="menuOpen === c.id"
                                        class="popup"
                                        @click.stop
                                        @keydown.escape.stop="onMenuEscape"
                                    >
                                        <button
                                            @click="
                                                startRename(c.id);
                                                menuOpen = null;
                                            "
                                        >
                                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <path d="M17 3a2.83 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z" />
                                            </svg>
                                            {{ t("chat.rename") }}
                                        </button>
                                        <button @click="openMove(c.id)">
                                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <path
                                                    d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
                                                />
                                            </svg>
                                            {{ t("chat.moveTo") }}
                                        </button>
                                        <button
                                            @click="
                                                enterSelect();
                                                menuOpen = null;
                                            "
                                        >
                                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <rect x="3" y="3" width="18" height="18" rx="3" />
                                                <path d="M8.5 12.5l3 3 5.5-6.5" />
                                            </svg>
                                            {{ t("chat.select") }}
                                        </button>
                                        <button
                                            class="danger"
                                            @click="
                                                removeConversation(c.id);
                                                menuOpen = null;
                                            "
                                        >
                                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                                <path
                                                    d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2m3 0v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6h14zM10 11v6M14 11v6"
                                                />
                                            </svg>
                                            {{ t("chat.remove") }}
                                        </button>
                                    </div>
                                </div>
                            </template>
                        </li>
                    </ul>
                </section>
            </div>
        </div>
        <footer class="sidebar-footer">
            <div class="row">
                <button class="settings" @click="onSettings">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <circle cx="12" cy="12" r="3" />
                        <path
                            d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"
                        />
                    </svg>
                    <span>{{ t("page.settings") }}</span>
                </button>
                <div class="user-wrap">
                    <button
                        class="user"
                        :aria-label="t('settings.account')"
                        :aria-expanded="userOpen"
                        @click="userOpen = !userOpen"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <circle cx="12" cy="8" r="3.5" />
                            <path d="M5 20a7 7 0 0 1 14 0" />
                        </svg>
                    </button>
                    <div v-if="userOpen" class="popup" @click.stop @keydown.escape="userOpen = false">
                        <span class="who">{{ me?.email }}</span>
                        <button class="signout" @click="onLogout">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9" />
                            </svg>
                            {{ t("auth.signOut") }}
                        </button>
                    </div>
                </div>
            </div>
        </footer>
        <div
            class="grip"
            role="separator"
            aria-orientation="vertical"
            tabindex="0"
            :aria-label="t('sidebar.resize')"
            :aria-valuemin="224"
            :aria-valuemax="416"
            :aria-valuenow="width ?? 272"
            @pointerdown="onGripDown"
            @pointermove="onGripMove"
            @pointerup="onGripUp"
            @pointercancel="onGripUp"
            @keydown="onGripKey"
        ></div>
        <!-- Bulk delete confirm: the one destructive action with a gate -->
        <ConfirmDialog
            v-model:open="confirmOpen"
            :title="t('chat.bulkDeleteTitle').replace('{n}', String(selected.length))"
            :body="t('chat.bulkDeleteBody')"
            :confirm-label="t('chat.remove')"
            :cancel-label="t('page.cancel')"
            @confirm="onConfirmBulk"
        />
        <!-- Group/project delete confirm: chats stay, unfiled. -->
        <ConfirmDialog
            v-model:open="containerConfirmOpen"
            :title="t('chat.deleteContainerTitle').replace('{title}', containerToDelete?.title ?? '')"
            :body="t('chat.deleteContainerBody')"
            :confirm-label="t('chat.remove')"
            :cancel-label="t('page.cancel')"
            @confirm="onConfirmContainerDelete"
        />
        <!-- Move one chat into a group or project, or out of its container. -->
        <MoveDialog v-model:open="moveOpen" :conversation-id="moveConversationId" />
    </aside>
</template>

<script lang="ts" setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { useChat } from "@/features/chat/composables/useChat";
import { useGroups } from "@/features/groups/composables/useGroups";
import { useProjects } from "@/features/projects/composables/useProjects";
import { useAuth } from "@/features/auth/composables/useAuth";
import { listArtifacts, type ArtifactKind } from "@/features/artifacts/api/artifacts";
import type { Conversation } from "@/features/chat/api/chat";
import MoveDialog from "@/features/chat/components/MoveDialog.vue";
import { t } from "@/i18n";
import { toastError } from "@/shared/composables/useToast";
import ConfirmDialog from "@/shared/components/ConfirmDialog.vue";

const props = defineProps<{ open?: boolean; hidden?: boolean }>();
const emit = defineEmits<{
    "open-settings": [];
    close: [];
    navigate: [];
    "toggle-hidden": [];
}>();

// Reads the shared chat state directly: sidebar and chat page work on the
// same conversations. `navigate` fires on every action that moves the user
// somewhere, so the shell can close the mobile drawer.
const {
    conversations,
    activeId,
    loadConversations,
    select,
    remove,
    removeBulk,
    rename,
    newChat,
    pendingGroup,
    pendingProject,
} = useChat();
const { groups, loadGroups, add: addGroup, rename: renameGroup, remove: removeGroup } = useGroups();
const { projects, loadProjects, add: addProject, save: saveProject, remove: removeProject } = useProjects();
const { me, logout } = useAuth();
const route = useRoute();
const router = useRouter();

// Chat list collapse (header chevron), per-item "…" menu and inline rename state
const collapsed = ref(false);
const menuOpen = ref<string | null>(null);
const sectionMenu = ref<string | null>(null);
const newMenuOpen = ref(false);
const userOpen = ref(false);
const editing = ref<string | null>(null);
const editValue = ref("");
const renameInput = ref<HTMLInputElement | null>(null);

// Group/project section collapse and inline rename state. Collapses are a
// per-device pick like the width, so they live in localStorage too.
const SECTIONS_KEY = "frammy.sidebar.collapsedSections";
const collapsedSections = ref<Record<string, boolean>>({});
const sectionEditing = ref<string | null>(null);
const sectionEditValue = ref("");

// New group/project inline form
const creating = ref<"group" | "project" | null>(null);
const newName = ref("");
const createInput = ref<HTMLInputElement | null>(null);

// Group/project delete confirm state
const containerConfirmOpen = ref(false);
const containerToDelete = ref<{ kind: "group" | "project"; id: string; title: string } | null>(null);

// Move-chat dialog state
const moveOpen = ref(false);
const moveConversationId = ref<string | null>(null);

const onArtifactsPage = computed(() => route.path.startsWith("/artifacts"));

// Artifact kinds for the sidebar's artifact mark. Kinds never change, so the
// map is fetched only when a chat links an artifact it does not know yet; a
// failed lookup leaves the design mark as the fallback.
const artifactKinds = ref<Record<string, ArtifactKind>>({});
let artifactKindsLoading = false;
async function loadArtifactKinds(): Promise<void> {
    const missing = conversations.value.some((c) => c.artifact_id && !(c.artifact_id in artifactKinds.value));
    if (!missing || artifactKindsLoading) return;
    artifactKindsLoading = true;
    try {
        const all = await listArtifacts();
        artifactKinds.value = Object.fromEntries(all.map((a) => [a.id, a.kind]));
    } catch {
        // keep the design mark
    } finally {
        artifactKindsLoading = false;
    }
}
watch(conversations, () => void loadArtifactKinds(), { immediate: true });
const onProjectsPage = computed(() => route.path.startsWith("/projects"));

interface Section {
    key: string;
    kind: "project" | "group" | "unfiled";
    id: string | null;
    title: string;
    chats: Conversation[];
}

// Sidebar sections: one per project, one per group, then unassigned chats
// (including chats whose container has not loaded yet). Filtering keeps the
// server's updated_at DESC order.
const sections = computed<Section[]>(() => {
    const projectIds = new Set(projects.value.map((p) => p.id));
    const groupIds = new Set(groups.value.map((g) => g.id));
    const byProject = new Map<string, Conversation[]>();
    const byGroup = new Map<string, Conversation[]>();
    const unfiled: Conversation[] = [];
    for (const c of conversations.value) {
        if (c.project_id && projectIds.has(c.project_id)) {
            const list = byProject.get(c.project_id) ?? [];
            list.push(c);
            byProject.set(c.project_id, list);
        } else if (c.group_id && groupIds.has(c.group_id)) {
            const list = byGroup.get(c.group_id) ?? [];
            list.push(c);
            byGroup.set(c.group_id, list);
        } else {
            unfiled.push(c);
        }
    }
    const out: Section[] = [];
    for (const p of projects.value) {
        out.push({
            key: `project:${p.id}`,
            kind: "project",
            id: p.id,
            title: p.title,
            chats: byProject.get(p.id) ?? [],
        });
    }
    for (const g of groups.value) {
        out.push({ key: `group:${g.id}`, kind: "group", id: g.id, title: g.name, chats: byGroup.get(g.id) ?? [] });
    }
    out.push({ key: "unfiled", kind: "unfiled", id: null, title: "", chats: unfiled });
    return out;
});

const isEmpty = computed(() => sections.value.every((s) => s.chats.length === 0));

// Bulk select mode: pick chats in the list, confirm in a dialog, one undo
// toast for the whole batch (the undo window replaces "are you sure" for
// single deletes; a batch gets both).
const selecting = ref(false);
const selected = ref<string[]>([]);
const confirmOpen = ref(false);

function enterSelect(): void {
    selecting.value = true;
    selected.value = [];
    menuOpen.value = null;
}

function exitSelect(): void {
    selecting.value = false;
    selected.value = [];
    confirmOpen.value = false;
}

function toggleSelected(id: string): void {
    selected.value = selected.value.includes(id)
        ? selected.value.filter((picked) => picked !== id)
        : [...selected.value, id];
}

async function onConfirmBulk(): Promise<void> {
    const ids = [...selected.value];
    try {
        await removeBulk(ids);
        exitSelect();
    } catch {
        toastError("chat.deleteFailed");
    }
}

// Sidebar width is a per-device pick, so localStorage is deliberate here:
// unlike language it is not an account setting. Width in px, null means the
// 17rem stylesheet default. The hidden (collapsed away) pick lives in the
// shell, next to the mobile drawer state.
const WIDTH_KEY = "frammy.sidebar.width";
const MIN_WIDTH = 224;
const MAX_WIDTH = 416;

const sidebarEl = ref<HTMLElement | null>(null);
const width = ref<number | null>(null);
const dragging = ref(false);
const drag = ref<{ startX: number; startWidth: number } | null>(null);

onMounted(() => {
    try {
        const stored = JSON.parse(localStorage.getItem(SECTIONS_KEY) ?? "{}");
        if (stored && typeof stored === "object" && !Array.isArray(stored)) {
            collapsedSections.value = stored as Record<string, boolean>;
        }
    } catch {
        // Corrupt or unavailable storage: start with every section open.
    }
    const storedWidth = Number(localStorage.getItem(WIDTH_KEY));
    if (storedWidth > 0) width.value = Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, storedWidth));
});

const widthStyle = computed(() => (width.value ? { width: `${width.value}px` } : undefined));

function currentWidth(): number {
    return sidebarEl.value?.offsetWidth ?? 272;
}

function persistWidth(): void {
    if (width.value) localStorage.setItem(WIDTH_KEY, String(Math.round(width.value)));
}

function onGripDown(event: PointerEvent): void {
    drag.value = { startX: event.clientX, startWidth: currentWidth() };
    dragging.value = true;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    document.body.style.userSelect = "none";
}

function onGripMove(event: PointerEvent): void {
    if (!drag.value) return;
    width.value = Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, drag.value.startWidth + event.clientX - drag.value.startX));
}

function onGripUp(event: PointerEvent): void {
    if (!drag.value) return;
    drag.value = null;
    dragging.value = false;
    document.body.style.userSelect = "";
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    persistWidth();
}

function onGripKey(event: KeyboardEvent): void {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    const base = width.value ?? currentWidth();
    width.value = Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, base + (event.key === "ArrowRight" ? 16 : -16)));
    persistWidth();
}

// Rename mode renders the input in place; it must hold focus immediately,
// or keyboard users lose their place.
watch(editing, () => nextTick(() => renameInput.value?.focus()));
// The section rename form sits inside a v-for, where a string ref resolves to
// an array: focus the single rendered input directly instead.
watch(sectionEditing, () => nextTick(() => document.querySelector<HTMLInputElement>(".section-edit input")?.focus()));
watch(creating, () => nextTick(() => createInput.value?.focus()));

function onSelect(id: string): void {
    select(id);
    void router.push(`/chat/${id}`);
    emit("navigate");
}

function onNew(): void {
    newChat();
    void router.push("/");
    emit("navigate");
}

function onArtifacts(): void {
    void router.push("/artifacts");
    emit("navigate");
}

function onProjects(): void {
    void router.push("/projects");
    emit("navigate");
}

function onSettings(): void {
    emit("open-settings");
    emit("navigate");
}

function toggleMenu(id: string): void {
    menuOpen.value = menuOpen.value === id ? null : id;
    sectionMenu.value = null;
    newMenuOpen.value = false;
}

function toggleNewMenu(): void {
    newMenuOpen.value = !newMenuOpen.value;
    menuOpen.value = null;
    sectionMenu.value = null;
}

function startRename(id: string): void {
    const conversation = conversations.value.find((c) => c.id === id);
    editValue.value = conversation?.title ?? "";
    editing.value = id;
}

function submitRename(id: string): void {
    if (editing.value !== id) return;
    editing.value = null;
    const title = editValue.value.trim();
    if (title) rename(id, title).catch(() => toastError("chat.renameFailed"));
}

// The undo toast (with the restore) is fired by useChat.remove; a failure
// surfaces here.
async function removeConversation(id: string): Promise<void> {
    try {
        await remove(id);
    } catch {
        toastError("chat.deleteFailed");
    }
}

function openMove(id: string): void {
    moveConversationId.value = id;
    moveOpen.value = true;
    menuOpen.value = null;
}

// --- Group/project sections ---

function isCollapsed(key: string): boolean {
    return Boolean(collapsedSections.value[key]);
}

function toggleSection(key: string): void {
    collapsedSections.value = { ...collapsedSections.value, [key]: !collapsedSections.value[key] };
    try {
        localStorage.setItem(SECTIONS_KEY, JSON.stringify(collapsedSections.value));
    } catch {
        // Storage full or blocked: collapse still applies for this session.
    }
}

function toggleSectionMenu(key: string): void {
    sectionMenu.value = sectionMenu.value === key ? null : key;
    menuOpen.value = null;
    newMenuOpen.value = false;
}

function onSectionMenuEscape(event: KeyboardEvent): void {
    const wrap = (event.currentTarget as HTMLElement).closest(".menu-wrap");
    wrap?.querySelector<HTMLElement>(".menu")?.focus();
    sectionMenu.value = null;
}

function openProject(section: Section): void {
    sectionMenu.value = null;
    if (section.kind === "project" && section.id) {
        void router.push(`/projects/${section.id}`);
        emit("navigate");
    }
}

function newChatIn(section: Section): void {
    sectionMenu.value = null;
    if (section.kind === "project" && section.id) {
        pendingProject.value = projects.value.find((p) => p.id === section.id) ?? null;
        pendingGroup.value = null;
    } else if (section.kind === "group" && section.id) {
        pendingGroup.value = groups.value.find((g) => g.id === section.id) ?? null;
        pendingProject.value = null;
    }
    newChat();
    void router.push("/");
    emit("navigate");
}

function startSectionRename(section: Section): void {
    sectionMenu.value = null;
    sectionEditValue.value = section.title;
    sectionEditing.value = section.key;
}

async function submitSectionRename(section: Section): Promise<void> {
    if (sectionEditing.value !== section.key) return;
    sectionEditing.value = null;
    if (!section.id) return;
    const value = sectionEditValue.value.trim();
    if (!value || value === section.title) return;
    try {
        if (section.kind === "group") await renameGroup(section.id, value);
        else await saveProject(section.id, { title: value });
    } catch {
        toastError(section.kind === "group" ? "groups.renameFailed" : "projects.renameFailed");
    }
}

function askDeleteContainer(section: Section): void {
    sectionMenu.value = null;
    if (!section.id) return;
    containerToDelete.value = {
        kind: section.kind === "group" ? "group" : "project",
        id: section.id,
        title: section.title,
    };
    containerConfirmOpen.value = true;
}

async function onConfirmContainerDelete(): Promise<void> {
    const target = containerToDelete.value;
    containerToDelete.value = null;
    if (!target) return;
    try {
        if (target.kind === "group") await removeGroup(target.id);
        else await removeProject(target.id);
        // The server unlinks the container's chats; refresh so they land in
        // the unfiled list.
        await loadConversations();
    } catch {
        toastError(target.kind === "group" ? "groups.deleteFailed" : "projects.deleteFailed");
    }
}

function startCreate(kind: "group" | "project"): void {
    newMenuOpen.value = false;
    creating.value = kind;
    newName.value = "";
}

async function submitCreate(): Promise<void> {
    const kind = creating.value;
    if (!kind) return;
    const name = newName.value.trim();
    if (!name) {
        creating.value = null;
        return;
    }
    creating.value = null;
    try {
        if (kind === "group") {
            await addGroup(name);
        } else {
            const project = await addProject(name);
            void router.push(`/projects/${project.id}`);
            emit("navigate");
        }
    } catch {
        toastError(kind === "group" ? "groups.createFailed" : "projects.createFailed");
    }
}

function onMenuEscape(event: KeyboardEvent): void {
    const wrap = (event.currentTarget as HTMLElement).closest(".menu-wrap");
    wrap?.querySelector<HTMLElement>(".menu")?.focus();
    menuOpen.value = null;
}

function closeMenus(event: MouseEvent): void {
    if (!(event.target as HTMLElement).closest(".menu-wrap, .user-wrap")) {
        menuOpen.value = null;
        sectionMenu.value = null;
        newMenuOpen.value = false;
        userOpen.value = false;
    }
}

async function onLogout(): Promise<void> {
    userOpen.value = false;
    await logout();
    router.push("/login");
}

function onKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape") return;
    if (selecting.value) {
        exitSelect();
        return;
    }
    if (props.open) emit("close");
}

// In hidden-overlay mode, hovering outside the sidebar closes it — but only
// past a leeway strip on the right edge, so dragging the resize grip (which
// pushes the pointer over the border) doesn't close the overlay. The grace
// period keeps the pointer resting on the reveal button from closing the
// overlay while it slides in.
const LEEWAY = 40;
let openedAt = 0;

watch(
    () => props.open,
    (open) => {
        if (open) openedAt = Date.now();
    },
);

function onDocMouseMove(event: MouseEvent): void {
    if (!props.open || !props.hidden || Date.now() - openedAt <= 350) return;
    const rect = sidebarEl.value?.getBoundingClientRect();
    if (rect && event.clientX > rect.right + LEEWAY) emit("close");
}

onMounted(() => {
    document.addEventListener("click", closeMenus);
    document.addEventListener("keydown", onKeydown);
    document.addEventListener("mousemove", onDocMouseMove);
    // The sidebar owns the chat list on every internal page, including the
    // artifacts library, so the initial load lives here rather than ChatPage.
    void loadConversations();
    loadGroups().catch(() => toastError("groups.loadFailed"));
    loadProjects().catch(() => toastError("projects.loadFailed"));
});
onUnmounted(() => {
    document.removeEventListener("click", closeMenus);
    document.removeEventListener("keydown", onKeydown);
    document.removeEventListener("mousemove", onDocMouseMove);
});
</script>

<style lang="scss" scoped>
.sidebar {
    display: flex;
    flex-direction: column;
    position: relative;
    width: 17rem;
    flex-shrink: 0;
    height: var(--app-height, 100dvh);
    background: var(--sidebar);
    padding: 0.8rem;
    overflow: hidden;
    transition: width 0.15s cubic-bezier(0.2, 0.7, 0.3, 1);

    &.dragging {
        transition: none;
    }

    // Off-canvas drawer on narrow screens, toggled by the shell
    @media all and (max-width: variables.$m) {
        position: fixed;
        inset-block: 0;
        left: 0;
        z-index: 70;
        transform: translateX(-100%);
        transition: transform 0.18s cubic-bezier(0.2, 0.7, 0.3, 1);
        padding-top: calc(0.8rem + env(safe-area-inset-top, 0px));
        padding-left: calc(0.8rem + env(safe-area-inset-left, 0px));
        padding-bottom: calc(0.8rem + env(safe-area-inset-bottom, 0px));

        &.open {
            transform: none;
        }

        // The rail and its toggle only make sense on desktop
        .collapse {
            display: none;
        }

        .grip {
            display: none;
        }
    }
}

.grip {
    position: absolute;
    top: 0;
    right: -0.25rem;
    z-index: 5;
    width: 0.5rem;
    height: 100%;
    border: none;
    background: transparent;
    cursor: col-resize;
    touch-action: none;

    &:hover,
    &:focus-visible {
        background: color-mix(in oklab, var(--accent) 25%, transparent);
    }
}

// Hidden mode, desktop only: the sidebar slides off-canvas like the mobile
// drawer; the shell shows a floating reveal button in its place
@media all and (min-width: variables.$m + 0.02px) {
    .sidebar.hidden {
        position: fixed;
        inset-block: 0;
        left: 0;
        z-index: 70;
        transform: translateX(-100%);
        transition: transform 0.18s cubic-bezier(0.2, 0.7, 0.3, 1);
    }

    .sidebar.hidden.open {
        transform: none;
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

.sidebar-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;

    h1 {
        margin: 0;
        padding: 0.2rem 0.6rem 1rem;
        min-width: 0;
    }

    .collapse {
        display: grid;
        place-items: center;
        flex-shrink: 0;
        width: 2rem;
        height: 2rem;
        margin: -0.24rem 0.4rem 1rem 0;
        padding: 0;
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
}

.sidebar-content {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
}

.new {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    width: 100%;
    text-align: left;
    padding: 0.55rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: var(--action);
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    margin-bottom: 0.45rem;

    &:hover {
        background: color-mix(in oklab, var(--accent) 85%, black);
    }

    &:active {
        background: color-mix(in oklab, var(--accent) 75%, black);
    }
}

// Desktop-style nav rows under New (the artifacts and projects libraries).
.nav {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    width: 100%;
    text-align: left;
    padding: 0.55rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    margin-bottom: 0.35rem;

    &:hover {
        background: var(--hover);
    }

    &.active {
        background: var(--raised);
    }

    &:last-of-type {
        margin-bottom: 0.8rem;
    }
}

.chats-header {
    display: flex;
    align-items: center;
    gap: 0.2rem;

    .header {
        flex: 1;
        min-width: 0;
    }
}

.create-form {
    margin: 0.25rem 0 0.35rem;

    input {
        width: 100%;
        box-sizing: border-box;
        padding: 0.45rem 0.6rem;
        border: 1px solid var(--accent);
        border-radius: 0.5rem;
        background: var(--raised);
        color: var(--text);
        font: inherit;
        outline: none;
    }
}

.sections {
    flex: 1;
    min-height: 0;
    margin: 0.4rem 0 0;
    overflow-y: auto;
}

.chat-section {
    margin-bottom: 0.15rem;

    // Chats inside a group or project sit indented under the section header.
    &.nested-section > ul {
        padding-left: 0.9rem;
    }
}

.section-head {
    display: flex;
    align-items: center;
    gap: 0.1rem;
}

.section-toggle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.35rem;
    text-align: left;
    padding: 0.4rem 0.5rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    .chevron {
        color: var(--muted);
        transition: transform 0.15s;

        &.collapsed {
            transform: rotate(-90deg);
        }
    }

    .section-name {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
}

// Quick "new chat in this group or project" next to the section's "…" menu.
.section-new {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 2rem;
    height: 2.25rem;
    border: none;
    border-radius: 0.4rem;
    background: none;
    color: var(--muted);
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    @media (pointer: coarse) {
        width: 2.75rem;
        height: 2.75rem;
    }
}

.section-edit {
    padding: 0 0.2rem 0.3rem;

    input {
        width: 100%;
        box-sizing: border-box;
        padding: 0.4rem 0.55rem;
        border: 1px solid var(--accent);
        border-radius: 0.5rem;
        background: var(--raised);
        color: var(--text);
        font: inherit;
        outline: none;
    }
}

.header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    text-align: left;
    padding: 0.4rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }

    .chevron {
        color: var(--muted);
        transition: transform 0.15s;

        &.collapsed {
            transform: rotate(-90deg);
        }
    }
}

.empty {
    margin: 0.5rem 0.2rem;
    color: var(--muted);
    font-size: 0.85rem;
}

// Chats linked to an artifact carry the artifact mark in place of the dot.
.artifact-mark {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    width: 1rem;
    color: var(--muted);

    .icon {
        width: 0.9rem;
        height: 0.9rem;
    }
}

ul li.active .artifact-mark {
    color: var(--accent);
}

// Private chats carry the asterisk mark in place of the dot. The slot keeps
// the dot's footprint so every row's title starts on the same axis; the
// larger glyph is centered on that slot's midpoint.
.private-mark {
    flex-shrink: 0;
    position: relative;
    width: 0.45rem;
    height: 0.45rem;
    color: var(--text);

    .icon {
        position: absolute;
        top: 50%;
        left: 50%;
        width: 1.05rem;
        height: 1.05rem;
        stroke-width: 2.6;
        transform: translate(-50%, -50%);
    }
}

ul li.active .private-mark {
    color: var(--accent);
}

// Select mode: count plus the batch actions, in the accent panel style.
.bulk-bar {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    margin: 0.4rem 0 0.6rem;
    padding: 0.45rem 0.6rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    background: var(--raised);

    .count {
        flex: 1;
        min-width: 0;
        color: var(--text);
        font-size: 0.85rem;
        font-weight: 600;
    }

    button {
        padding: 0.35rem 0.6rem;
        border: none;
        border-radius: 0.4rem;
        background: none;
        color: var(--text);
        font: inherit;
        font-size: 0.85rem;
        font-weight: 600;
        cursor: pointer;

        &:hover {
            background: var(--hover);
        }

        &.bulk-danger:disabled {
            color: var(--muted);
            cursor: not-allowed;
        }

        &.bulk-danger:not(:disabled) {
            color: var(--danger);
        }
    }
}

// Shared "…" menu and its popup: chat rows, section headers and the "+" new
// container menu all use the same look.
.menu-wrap {
    position: relative;
    display: flex;
    align-items: center;

    .menu {
        display: grid;
        place-items: center;
        width: 2rem;
        height: 2.25rem;
        border: none;
        border-radius: 0.4rem;
        background: none;
        color: var(--muted);
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }

        // Comfortable target under fingers
        @media (pointer: coarse) {
            width: 2.75rem;
            height: 2.75rem;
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

ul {
    list-style: none;
    margin: 0;
    padding: 0;

    li {
        display: flex;
        align-items: stretch;
        border-radius: 0.5rem;

        &:hover {
            background: var(--hover);
        }

        &.active {
            background: var(--raised);

            .dot {
                background: var(--accent);
                border-color: var(--accent);
            }
        }

        .pick {
            flex: 1;
            min-width: 0;
            display: flex;
            align-items: center;
            gap: 0.5rem;
            text-align: left;
            padding: 0.45rem 0.6rem;
            border: none;
            background: none;
            color: var(--text);
            cursor: pointer;
            font: inherit;

            // Generous rows under fingers
            @media (pointer: coarse) {
                padding-block: 0.65rem;
            }

            .dot {
                flex-shrink: 0;
                width: 0.45rem;
                height: 0.45rem;
                border: 1px solid var(--muted);
                border-radius: 50%;

                // select mode swaps the dot for a checkbox, no animation
                &.selecting {
                    width: 1rem;
                    height: 1rem;
                    border-radius: 0.25rem;
                }

                &.selecting.on {
                    border-color: var(--accent);
                    background: var(--accent);
                }
            }

            .title {
                font-size: 0.9rem;
                overflow: hidden;
                text-overflow: ellipsis;
                white-space: nowrap;
            }
        }

        .edit {
            flex: 1;

            input {
                width: 100%;
                box-sizing: border-box;
                padding: 0.45rem 0.6rem;
                border: 1px solid var(--accent);
                border-radius: 0.5rem;
                background: var(--raised);
                color: var(--text);
                font: inherit;
                outline: none;
            }
        }
    }
}

.sidebar-footer {
    .row {
        display: flex;
        align-items: stretch;
        gap: 0.3rem;
    }

    .settings {
        flex: 1;
        min-width: 0;
        display: flex;
        align-items: center;
        gap: 0.5rem;
        text-align: left;
        padding: 0.55rem 0.6rem;
        border: none;
        border-radius: 0.5rem;
        background: none;
        color: var(--muted);
        font: inherit;
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }
    }

    .user-wrap {
        position: relative;
        display: flex;

        .user {
            display: grid;
            place-items: center;
            width: 2.4rem;
            border: none;
            border-radius: 0.5rem;
            background: none;
            color: var(--muted);
            cursor: pointer;

            &:hover {
                background: var(--hover);
                color: var(--text);
            }

            // Comfortable target under fingers
            @media (pointer: coarse) {
                width: 2.75rem;
            }
        }

        .popup {
            position: absolute;
            bottom: calc(100% + 0.4rem);
            right: 0;
            z-index: 10;
            min-width: 11rem;
            display: flex;
            flex-direction: column;
            gap: 0.2rem;
            padding: 0.5rem;
            background: var(--raised);
            border: 1px solid var(--border);
            border-radius: 0.5rem;
            box-shadow: 0 4px 12px rgb(0 0 0 / 0.25);

            .who {
                font-size: 0.85rem;
                color: var(--text);
                padding: 0.2rem 0.3rem;
                overflow-wrap: anywhere;
            }

            .signout {
                display: flex;
                align-items: center;
                gap: 0.5rem;
                text-align: left;
                padding: 0.45rem 0.5rem;
                border: none;
                border-radius: 0.4rem;
                background: none;
                color: var(--text);
                cursor: pointer;
                font: inherit;

                &:hover {
                    background: var(--hover);
                    color: var(--danger);
                }
            }
        }
    }
}

@media (prefers-reduced-motion: reduce) {
    .sidebar {
        transition: none;
    }
}
</style>
