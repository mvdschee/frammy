<template>
    <form class="composer" :class="{ 'drop-active': draggingFiles, 'is-private': isPrivate }" @submit.prevent="submit">
        <span
            v-if="isPrivate"
            class="private-badge"
            :title="privateNote || t('chat.private')"
            :aria-label="t('chat.private')"
        >
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <rect x="3" y="11" width="18" height="11" rx="2" />
                <path d="M7 11V7a5 5 0 0 1 10 0v4" />
            </svg>
        </span>
        <div v-if="draggingFiles" class="drop-overlay" aria-hidden="true">
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                <path d="M14 2v4a2 2 0 0 0 2 2h4" />
                <path d="M12 18v-6M9 15l3-3 3 3" />
            </svg>
            <span>{{ t("chat.dropFiles") }}</span>
        </div>
        <ul v-if="pendingAttachments.length" class="attachments">
            <li
                v-for="(pending, index) in pendingAttachments"
                :key="pending.key"
                :class="{ image: pending.url, file: !pending.url }"
            >
                <img v-if="pending.url" :src="pending.url" alt="" />
                <template v-else>
                    <svg class="file-icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                        <path d="M14 2v4a2 2 0 0 0 2 2h4" />
                    </svg>
                    <span class="file-meta">
                        <span class="file-name">{{ pending.file.name }}</span>
                        <span class="file-size">{{ formatBytes(pending.file.size) }}</span>
                    </span>
                </template>
                <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="removePending(index)">
                    ✕
                </button>
            </li>
        </ul>
        <!-- The draft chips share a single wrapping row. The linked design
             system collapses to an icon that sits at its left, so it stays
             visible and one click opens its latest chat (or the library when
             it has none) without taking a full row. -->
        <div
            v-if="linkedSystem || pendingDesignRef || pendingArtifact || pendingGroup || pendingProject"
            class="draft-row"
        >
            <button
                v-if="linkedSystem"
                type="button"
                class="system-chip"
                :aria-label="t('chat.openLinkedSystem')"
                @click="openLinkedSystem"
            >
                <span class="pill">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path
                            d="M12 21a9 9 0 1 1 9-9c0 2-1.5 3.2-3 3.2h-1.6a1.9 1.9 0 0 0-1.4 3.1c.3.4.5.8.5 1.2 0 .8-.7 1.5-1.5 1.5z"
                        />
                        <circle cx="7.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                        <circle cx="12" cy="7.5" r="0.55" style="fill: currentColor; stroke: none" />
                        <circle cx="16.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                    </svg>
                    <span class="name">{{ linkedSystem.title }}</span>
                    <span class="badge">{{ t("artifacts.kindDesignSystem") }}</span>
                    <svg class="go" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="m9 6 6 6-6 6" />
                    </svg>
                </span>
            </button>
            <ul v-if="pendingDesignRef" class="artifact-draft design-ref-draft">
                <li>
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M5 3l14 7-6 2-2 6z" />
                    </svg>
                    <span class="name">
                        {{ t("chat.selectedElement").replace("{name}", designRefFileLabel(pendingDesignRef.file)) }}
                    </span>
                    <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="clearDesignRef">
                        ✕
                    </button>
                </li>
            </ul>
            <ul v-if="pendingArtifact || pendingGroup || pendingProject" class="artifact-draft">
                <li v-if="pendingArtifact">
                    <svg
                        v-if="pendingArtifact.kind === 'design_system'"
                        class="icon"
                        viewBox="0 0 24 24"
                        aria-hidden="true"
                    >
                        <path
                            d="M12 21a9 9 0 1 1 9-9c0 2-1.5 3.2-3 3.2h-1.6a1.9 1.9 0 0 0-1.4 3.1c.3.4.5.8.5 1.2 0 .8-.7 1.5-1.5 1.5z"
                        />
                        <circle cx="7.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                        <circle cx="12" cy="7.5" r="0.55" style="fill: currentColor; stroke: none" />
                        <circle cx="16.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                    </svg>
                    <svg v-else class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <rect x="3" y="3" width="18" height="18" rx="3" />
                        <path d="M3 9h18M9 21V9" />
                    </svg>
                    <span class="name">{{ pendingArtifact.title }}</span>
                    <span v-if="pendingArtifact.kind === 'design_system'" class="badge">
                        {{ t("artifacts.kindDesignSystem") }}
                    </span>
                    <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="clearArtifact">
                        ✕
                    </button>
                </li>
                <li v-if="pendingGroup">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                    </svg>
                    <span class="name">{{ pendingGroup.name }}</span>
                    <button
                        type="button"
                        class="remove"
                        :aria-label="t('chat.attachRemove')"
                        @click="pendingGroup = null"
                    >
                        ✕
                    </button>
                </li>
                <li v-if="pendingProject">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                    </svg>
                    <span class="name">{{ pendingProject.title }}</span>
                    <button
                        type="button"
                        class="remove"
                        :aria-label="t('chat.attachRemove')"
                        @click="pendingProject = null"
                    >
                        ✕
                    </button>
                </li>
            </ul>
        </div>
        <textarea
            ref="area"
            v-model="draft"
            :placeholder="t('chat.messagePlaceholder')"
            rows="1"
            :disabled="busy || locked"
            @input="resize"
            @keydown.enter.exact.prevent="submit"
        />
        <p v-if="attachmentError" class="attach-error" role="alert">{{ t(attachmentError) }}</p>
        <div class="row">
            <div class="slot">
                <slot name="left" />
                <div ref="addWrap" class="add-wrap">
                    <button
                        type="button"
                        class="add"
                        :aria-label="t('chat.addMenu')"
                        aria-haspopup="menu"
                        :aria-expanded="menuOpen"
                        @click="toggleMenu"
                    >
                        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                            <path
                                d="M12 5v14M5 12h14"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="2"
                                stroke-linecap="round"
                            />
                        </svg>
                    </button>
                    <div v-if="menuOpen" class="add-menu" role="menu" @click.stop>
                        <button type="button" class="menu-item" role="menuitem" @click="onAttachFiles">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                                <path d="M14 2v4a2 2 0 0 0 2 2h4" />
                            </svg>
                            <span class="menu-label">{{ t("chat.attachFiles") }}</span>
                        </button>
                        <!-- New chat only: pick or create a design. Design
                             systems have their own submenu below and are not
                             part of this picker. -->
                        <template v-if="allowArtifact">
                            <hr />
                            <button
                                type="button"
                                class="menu-item"
                                :class="{ active: showArtifacts }"
                                role="menuitem"
                                aria-haspopup="menu"
                                :aria-expanded="showArtifacts"
                                @click="toggleArtifacts"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <rect x="3" y="3" width="18" height="18" rx="3" />
                                    <path d="M3 9h18M9 21V9" />
                                </svg>
                                <span class="menu-label">{{ t("artifacts.libraryTitle") }}</span>
                                <svg class="chev" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="m9 6 6 6-6 6" />
                                </svg>
                            </button>
                            <div v-if="showArtifacts" class="submenu" role="menu">
                                <button
                                    type="button"
                                    class="menu-item"
                                    role="menuitem"
                                    :disabled="creatingArtifact"
                                    @click="createNewArtifact('design')"
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path
                                            d="M12 5v14M5 12h14"
                                            fill="none"
                                            stroke="currentColor"
                                            stroke-width="2"
                                            stroke-linecap="round"
                                        />
                                    </svg>
                                    <span class="menu-label">{{ t("artifacts.newDesign") }}</span>
                                </button>
                                <p v-if="creatingArtifact" class="menu-note">{{ t("page.loading") }}</p>
                                <p v-else-if="artifactsLoading" class="menu-note">{{ t("page.loading") }}</p>
                                <p v-else-if="artifactsFailed" class="menu-note">{{ t("artifacts.loadFailed") }}</p>
                                <p v-else-if="artifacts.length === 0" class="menu-note">{{ t("artifacts.empty") }}</p>
                                <template v-else>
                                    <!-- Divider: new items above, the current designs below. -->
                                    <hr />
                                    <button
                                        v-for="artifact in artifacts"
                                        :key="artifact.id"
                                        type="button"
                                        class="menu-item"
                                        role="menuitemradio"
                                        :aria-checked="pendingArtifact?.id === artifact.id"
                                        @click="toggleArtifact(artifact)"
                                    >
                                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <rect x="3" y="3" width="18" height="18" rx="3" />
                                            <path d="M3 9h18M9 21V9" />
                                        </svg>
                                        <span class="menu-label">{{ artifact.title }}</span>
                                        <svg
                                            v-if="pendingArtifact?.id === artifact.id"
                                            class="check"
                                            viewBox="0 0 16 16"
                                            aria-hidden="true"
                                        >
                                            <path
                                                d="M3 8.5 6.5 12 13 4.5"
                                                fill="none"
                                                stroke="currentColor"
                                                stroke-width="1.8"
                                                stroke-linecap="round"
                                                stroke-linejoin="round"
                                            />
                                        </svg>
                                    </button>
                                </template>
                            </div>
                        </template>
                        <!-- The design-system submenu. With a design artifact
                             (a pending design in the hero, or an existing
                             chat's artifact) it links a system to that
                             artifact. Otherwise (the hero before an artifact
                             is picked) picking a system makes it the chat's
                             own artifact. An existing chat shows the row only
                             when it has an artifact. -->
                        <template v-if="artifactId || allowArtifact">
                            <hr />
                            <button
                                type="button"
                                class="menu-item"
                                :class="{ active: showSystems }"
                                role="menuitem"
                                aria-haspopup="menu"
                                :aria-expanded="showSystems"
                                @click="toggleSystems"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <path
                                        d="M12 21a9 9 0 1 1 9-9c0 2-1.5 3.2-3 3.2h-1.6a1.9 1.9 0 0 0-1.4 3.1c.3.4.5.8.5 1.2 0 .8-.7 1.5-1.5 1.5z"
                                    />
                                    <circle cx="7.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                                    <circle cx="12" cy="7.5" r="0.55" style="fill: currentColor; stroke: none" />
                                    <circle cx="16.5" cy="10.5" r="0.55" style="fill: currentColor; stroke: none" />
                                </svg>
                                <span class="menu-label">{{ t("artifacts.kindDesignSystem") }}</span>
                                <svg class="chev" viewBox="0 0 24 24" aria-hidden="true">
                                    <path d="m9 6 6 6-6 6" />
                                </svg>
                            </button>
                            <div v-if="showSystems" class="submenu" role="menu">
                                <!-- New chat only: creates a design system and
                                     links or attaches it right away. -->
                                <button
                                    v-if="allowArtifact"
                                    type="button"
                                    class="menu-item"
                                    role="menuitem"
                                    :disabled="creatingArtifact"
                                    @click="createNewArtifact('design_system')"
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path
                                            d="M12 5v14M5 12h14"
                                            fill="none"
                                            stroke="currentColor"
                                            stroke-width="2"
                                            stroke-linecap="round"
                                        />
                                    </svg>
                                    <span class="menu-label">{{ t("artifacts.newDesignSystem") }}</span>
                                </button>
                                <hr v-if="allowArtifact" />
                                <p v-if="systemsLoading" class="menu-note">{{ t("page.loading") }}</p>
                                <p v-else-if="systemsFailed" class="menu-note">
                                    {{ t("artifacts.loadFailed") }}
                                </p>
                                <p v-else-if="systems.length === 0" class="menu-note">
                                    {{ t("chat.designSystemsEmpty") }}
                                </p>
                                <template v-else>
                                    <button
                                        v-for="system in systems"
                                        :key="system.id"
                                        type="button"
                                        class="menu-item"
                                        role="menuitemradio"
                                        :aria-checked="isSystemSelected(system)"
                                        :disabled="linkMode && linkBusy"
                                        @click="chooseSystem(system)"
                                    >
                                        <svg v-if="linkMode" class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                            <path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7" />
                                            <path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" />
                                        </svg>
                                        <svg v-else class="icon" viewBox="0 0 24 24" aria-hidden="true">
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
                                        <span class="menu-label">{{ system.title }}</span>
                                        <svg
                                            v-if="isSystemSelected(system)"
                                            class="check"
                                            viewBox="0 0 16 16"
                                            aria-hidden="true"
                                        >
                                            <path
                                                d="M3 8.5 6.5 12 13 4.5"
                                                fill="none"
                                                stroke="currentColor"
                                                stroke-width="1.8"
                                                stroke-linecap="round"
                                                stroke-linejoin="round"
                                            />
                                        </svg>
                                    </button>
                                </template>
                            </div>
                        </template>
                    </div>
                </div>
                <input ref="picker" type="file" multiple hidden @change="onPicked" />
            </div>
            <div class="slot">
                <slot name="right" />
                <!-- Hero only: marks the next chat private before the first
                     message. Irreversible once the chat exists, so it lives
                     on the creation-time composer and nowhere else. -->
                <button
                    v-if="allowArtifact"
                    type="button"
                    class="private"
                    :class="{ active: pendingPrivate }"
                    :aria-pressed="pendingPrivate"
                    :aria-label="t('chat.private')"
                    :title="t('chat.private')"
                    @click="pendingPrivate = !pendingPrivate"
                >
                    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                        <rect x="3" y="11" width="18" height="11" rx="2" />
                        <path d="M7 11V7a5 5 0 0 1 10 0v4" />
                    </svg>
                </button>
                <!-- While a reply streams, the send button becomes stop: it
                     halts generation server-side; partial output persists. -->
                <button v-if="busy" type="button" class="send stop" :aria-label="t('chat.stop')" @click="onStop">
                    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                        <rect x="6" y="6" width="12" height="12" rx="2" fill="currentColor" />
                    </svg>
                </button>
                <button
                    v-else-if="draft.trim() !== '' || pendingAttachments.length || pendingDesignRef"
                    type="submit"
                    class="send"
                    :disabled="locked"
                >
                    ↑
                </button>
            </div>
        </div>
    </form>
</template>

<script lang="ts" setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { formatBytes } from "@/shared/utils";
import { toastError } from "@/shared/composables/useToast";
import { useChat } from "@/features/chat/composables/useChat";
import { designRefFileLabel } from "../lib/designRef";
import {
    addArtifactLink,
    createArtifact,
    listArtifactLinks,
    listArtifacts,
    removeArtifactLink,
    type ArtifactKind,
    type ArtifactListItem,
} from "@/features/artifacts/api/artifacts";

// `locked` blocks the composer without the busy state's stop button: the
// conversation is hard-capped and must be compacted before the next send.
// `allowArtifact` adds the creation flows to the "+" menu (hero composer
// only): a new chat can start on a fresh design or design system; an
// existing chat keeps the artifact it started with. `artifactId` is the
// artifact the chat is (or, in the hero, will be) linked to; it enables the
// design-system submenu, whose links live on that artifact. `draggingFiles`
// drives the drag-over highlight/overlay while files are dragged anywhere on
// the page. `isPrivate` marks the composer of a private conversation with the
// lock badge; `privateNote` is that badge's tooltip (what private means).
const props = defineProps<{
    busy: boolean;
    locked?: boolean;
    allowArtifact?: boolean;
    artifactId?: string | null;
    draggingFiles?: boolean;
    isPrivate?: boolean;
    privateNote?: string;
}>();
const emit = defineEmits<{ send: [content: string] }>();

const {
    pendingAttachments,
    pendingDesignRef,
    pendingArtifact,
    pendingGroup,
    pendingProject,
    pendingPrivate,
    attachmentError,
    attach,
    removePending,
    clearDesignRef,
    stop,
} = useChat();

const menuOpen = ref(false);
const showArtifacts = ref(false);
const addWrap = ref<HTMLElement | null>(null);
const router = useRouter();
const artifacts = ref<ArtifactListItem[]>([]);
const artifactsLoading = ref(false);
const artifactsFailed = ref(false);
const creatingArtifact = ref(false);

// Designs only: design systems are picked and created through their own
// submenu below, never through this picker.
async function loadArtifacts(): Promise<void> {
    artifactsLoading.value = true;
    artifactsFailed.value = false;
    try {
        const owned = await listArtifacts();
        artifacts.value = owned.filter((a) => a.kind === "design");
    } catch {
        artifactsFailed.value = true;
    } finally {
        artifactsLoading.value = false;
    }
}

function toggleMenu(): void {
    menuOpen.value = !menuOpen.value;
    if (!menuOpen.value) {
        showArtifacts.value = false;
        showSystems.value = false;
        return;
    }
    if (props.allowArtifact) void loadArtifacts();
}

function closeMenu(): void {
    menuOpen.value = false;
    showArtifacts.value = false;
    showSystems.value = false;
}

function onAttachFiles(): void {
    closeMenu();
    picker.value?.click();
}

function toggleArtifacts(): void {
    showArtifacts.value = !showArtifacts.value;
}

function toggleArtifact(artifact: ArtifactListItem): void {
    pendingArtifact.value = pendingArtifact.value?.id === artifact.id ? null : artifact;
    closeMenu();
}

// Creates a fresh artifact of the picked kind right from the menu and
// attaches it to the next new chat, so starting one needs no detour through
// the library page. A new design system follows the same rule as picking
// one: it links to the pending design, or becomes the chat's artifact.
async function createNewArtifact(kind: ArtifactKind): Promise<void> {
    creatingArtifact.value = true;
    const titleKey = kind === "design" ? "artifacts.defaultTitle" : "artifacts.defaultDesignSystemTitle";
    try {
        const artifact = await createArtifact({ title: t(titleKey), kind });
        const item: ArtifactListItem = { ...artifact, latest_conversation_id: null };
        if (kind === "design_system" && linkMode.value) {
            try {
                await addSystemLink(item);
                systems.value = [...systems.value, item];
            } catch {
                toastError("artifacts.linkAddFailed");
            }
        } else {
            pendingArtifact.value = item;
        }
        closeMenu();
    } finally {
        creatingArtifact.value = false;
    }
}

function clearArtifact(): void {
    pendingArtifact.value = null;
}

// --- Design-system submenu (the "+" menu's "Design system" submenu) ---
//
// Two modes share the submenu. With a design artifact (a pending design in
// the hero, or an existing chat's artifact) the list links a system to that
// artifact. Otherwise (the hero before a design is picked, or with a design
// system itself pending) the list picks the design system that becomes the
// chat's own artifact.

const showSystems = ref(false);
const systems = ref<ArtifactListItem[]>([]);
const linkedSystems = ref<Set<string>>(new Set());
const linkedSystem = ref<ArtifactListItem | null>(null);
const systemsLoading = ref(false);
const systemsFailed = ref(false);
const linkBusy = ref(false);

// A design is the link target; a pending design system is the chat's own
// artifact, so the list picks it instead of linking it.
const linkMode = computed(() =>
    props.allowArtifact ? pendingArtifact.value?.kind === "design" : props.artifactId !== null,
);

function isSystemSelected(system: ArtifactListItem): boolean {
    return linkMode.value ? linkedSystems.value.has(system.id) : pendingArtifact.value?.id === system.id;
}

async function loadSystemState(): Promise<void> {
    const [all, links] = await Promise.all([
        listArtifacts(),
        linkMode.value && props.artifactId ? listArtifactLinks(props.artifactId) : Promise.resolve([]),
    ]);
    systems.value = all.filter((a) => a.kind === "design_system");
    linkedSystems.value = new Set(links.map((l) => l.id));
    linkedSystem.value = systems.value.find((s) => linkedSystems.value.has(s.id)) ?? null;
}

async function toggleSystems(): Promise<void> {
    showSystems.value = !showSystems.value;
    if (!showSystems.value) return;
    systemsLoading.value = true;
    systemsFailed.value = false;
    try {
        await loadSystemState();
    } catch {
        systemsFailed.value = true;
    } finally {
        systemsLoading.value = false;
    }
}

// Keeps the linked-system chip in step with the chat's artifact without a
// submenu visit; a failed quiet refresh just leaves the chip stale.
watch(
    () => props.artifactId,
    (id) => {
        if (!id) {
            linkedSystem.value = null;
            return;
        }
        void loadSystemState().catch(() => {});
    },
    { immediate: true },
);

function chooseSystem(system: ArtifactListItem): void {
    if (linkMode.value) {
        void toggleSystemLink(system);
        return;
    }
    pendingArtifact.value = pendingArtifact.value?.id === system.id ? null : system;
    closeMenu();
}

// Links live on the artifact, so the toggle works for any chat that has (or
// is about to get) one; unlinking reads a missing link as an error. One
// design system per chat: picking a new one swaps it in, so the linked set
// here never grows beyond one.
async function addSystemLink(system: ArtifactListItem): Promise<void> {
    if (!props.artifactId) return;
    for (const id of linkedSystems.value) {
        await removeArtifactLink(props.artifactId, id);
    }
    await addArtifactLink(props.artifactId, system.id);
    linkedSystems.value = new Set([system.id]);
    linkedSystem.value = system;
}

async function toggleSystemLink(system: ArtifactListItem): Promise<void> {
    if (!props.artifactId || linkBusy.value) return;
    linkBusy.value = true;
    const linked = linkedSystems.value.has(system.id);
    try {
        if (linked) {
            await removeArtifactLink(props.artifactId, system.id);
            const next = new Set(linkedSystems.value);
            next.delete(system.id);
            linkedSystems.value = next;
            linkedSystem.value = null;
        } else {
            await addSystemLink(system);
        }
    } catch {
        toastError(linked ? "artifacts.linkUnlinkFailed" : "artifacts.linkAddFailed");
    } finally {
        linkBusy.value = false;
    }
}

// Opens the active design system: its latest chat when it has one, the
// library otherwise.
function openLinkedSystem(): void {
    const target = linkedSystem.value;
    if (!target) return;
    void router.push(target.latest_conversation_id ? `/chat/${target.latest_conversation_id}` : "/artifacts");
}

function onDocumentClick(event: MouseEvent): void {
    if (menuOpen.value && !addWrap.value?.contains(event.target as Node)) closeMenu();
}

function onDocumentKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || !menuOpen.value) return;
    if (showArtifacts.value) {
        showArtifacts.value = false;
        return;
    }
    if (showSystems.value) {
        showSystems.value = false;
        return;
    }
    closeMenu();
    addWrap.value?.querySelector<HTMLElement>(".add")?.focus();
}

onMounted(() => {
    document.addEventListener("click", onDocumentClick);
    document.addEventListener("keydown", onDocumentKeydown);
});
onUnmounted(() => {
    document.removeEventListener("click", onDocumentClick);
    document.removeEventListener("keydown", onDocumentKeydown);
});

function onStop(): void {
    void stop();
}

const draft = ref("");
const area = ref<HTMLTextAreaElement | null>(null);
const picker = ref<HTMLInputElement | null>(null);

// The textarea grows with its content, up to a cap; past the cap it scrolls.
function resize(): void {
    const el = area.value;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
}

watch(draft, () => nextTick(resize));

// A fresh pick brings the user straight to the composer to say what to change.
watch(
    () => pendingDesignRef.value,
    (reference) => {
        if (reference) nextTick(() => area.value?.focus());
    },
);

function onPicked(): void {
    const files = Array.from(picker.value?.files ?? []);
    if (files.length) attach(files);
    if (picker.value) picker.value.value = "";
}

function submit(): void {
    const content = draft.value.trim();
    // An attachment-only or reference-only message is valid: text may be
    // empty while files or a picked element wait.
    if ((!content && !pendingAttachments.value.length && !pendingDesignRef.value) || props.busy || props.locked) return;
    emit("send", content);
    draft.value = "";
}
</script>

<style lang="scss" scoped>
.composer {
    position: relative;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 1.25rem;
    padding: 0.9rem 1rem 0.55rem;

    &:focus-within,
    &.drop-active {
        border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
    }

    // A private conversation's composer is outlined in gray, with a small
    // lock interrupting the border at its top-left corner.
    &.is-private {
        border-color: color-mix(in oklab, var(--muted) 45%, var(--border));

        .private-badge {
            position: absolute;
            top: -0.65rem;
            left: 0.55rem;
            display: grid;
            place-items: center;
            width: 1.3rem;
            height: 1.3rem;
            border-radius: 999px;
            background: var(--raised);
            color: var(--text);

            svg {
                width: 0.85rem;
                height: 0.85rem;
                fill: none;
                stroke: currentColor;
                stroke-width: 2.3;
                stroke-linecap: round;
                stroke-linejoin: round;
            }
        }
    }

    &.drop-active {
        border-color: var(--accent);
    }

    .drop-overlay {
        position: absolute;
        inset: 0;
        z-index: 6;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 0.35rem;
        border: 1px dashed var(--accent);
        border-radius: inherit;
        background: color-mix(in oklab, var(--accent) 12%, var(--raised));
        color: var(--text);
        font-size: 0.85rem;
        pointer-events: none;

        svg {
            width: 1.35rem;
            height: 1.35rem;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
        }
    }

    @media all and (max-width: variables.$m) {
        padding: 0.55rem;
    }

    textarea {
        display: block;
        width: 100%;
        max-height: 10rem;
        overflow-y: auto;
        resize: none;
        border: none;
        background: none;
        color: var(--text);
        font: inherit;
        line-height: 1.5;
        outline: none;

        &::placeholder {
            color: var(--muted);
        }

        &:disabled {
            opacity: 0.6;
        }
    }

    .attachments {
        display: flex;
        flex-wrap: wrap;
        gap: 0.4rem;
        margin: 0 0 0.5rem;
        padding: 0;
        list-style: none;

        li {
            position: relative;
            height: 4rem;
        }

        li.image {
            width: 4rem;
        }

        li.file {
            display: flex;
            align-items: center;
            gap: 0.5rem;
            max-width: 13rem;
            padding: 0.55rem 1.4rem 0.55rem 0.65rem;
            border: 1px solid var(--border);
            border-radius: 0.6rem;
            background: var(--bg);
        }

        img {
            width: 100%;
            height: 100%;
            object-fit: cover;
            border-radius: 0.6rem;
            display: block;
        }

        .file-icon {
            flex-shrink: 0;
            width: 1.2rem;
            height: 1.2rem;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
            color: var(--accent);
        }

        .file-meta {
            display: flex;
            flex-direction: column;
            min-width: 0;
        }

        .file-name {
            font-size: 0.8rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }

        .file-size {
            font-size: 0.7rem;
            color: var(--muted);
        }

        .remove {
            position: absolute;
            top: -0.35rem;
            right: -0.35rem;
            width: 1.25rem;
            height: 1.25rem;
            padding: 0;
            border: none;
            border-radius: 999px;
            background: var(--action, #383547);
            color: var(--text);
            font-size: 0.7rem;
            line-height: 1;
            cursor: pointer;
        }
    }

    .artifact-draft {
        list-style: none;
        margin: 0 0 0.5rem;
        padding: 0;

        li {
            display: inline-flex;
            align-items: center;
            gap: 0.4rem;
            max-width: 100%;
            padding: 0.25rem 0.45rem 0.25rem 0.55rem;
            border: 1px solid var(--border);
            border-radius: 999px;
            background: var(--bg);
            font-size: 0.82rem;
        }

        .icon {
            flex-shrink: 0;
            width: 0.9rem;
            height: 0.9rem;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
            color: var(--muted);
        }

        .name {
            min-width: 0;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }

        .badge {
            flex-shrink: 0;
            display: inline-flex;
            padding: 0.1rem 0.45rem;
            border-radius: 999px;
            background: color-mix(in oklab, var(--muted) 14%, transparent);
            color: var(--muted);
            font-size: 0.68rem;
            font-weight: 600;
            letter-spacing: 0.03em;
            text-transform: uppercase;
        }

        .remove {
            flex-shrink: 0;
            display: grid;
            place-items: center;
            width: 1.15rem;
            height: 1.15rem;
            padding: 0;
            border: none;
            border-radius: 50%;
            background: none;
            color: var(--muted);
            font-size: 0.7rem;
            line-height: 1;
            cursor: pointer;

            &:hover {
                color: var(--text);
                background: var(--hover);
            }
        }
    }

    .draft-row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 0.4rem;
        margin: 0 0 0.5rem;

        .artifact-draft {
            display: flex;
            flex-wrap: wrap;
            gap: 0.4rem;
            margin: 0;
        }

        .system-chip {
            position: relative;
            flex-shrink: 0;
            width: 1.7rem;
            height: 1.7rem;
            padding: 0;
            border: none;
            background: none;
            cursor: pointer;

            // Collapsed to a circle around the icon; on hover or keyboard focus
            // it expands into the full pill, overlaying the chips to its right
            // instead of shifting them.
            .pill {
                position: absolute;
                top: 0;
                left: 0;
                z-index: 6;
                display: flex;
                align-items: center;
                gap: 0.4rem;
                width: max-content;
                max-width: 1.7rem;
                height: 100%;
                overflow: hidden;
                padding: 0 0.32rem;
                border: 1px solid var(--border);
                border-radius: 999px;
                background: var(--bg);
                color: var(--text);
                font-size: 0.82rem;
                transition:
                    max-width 0.18s ease,
                    border-color 0.12s ease,
                    background 0.12s ease;
            }

            &:hover .pill,
            &:focus-visible .pill {
                max-width: 22rem;
                border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
                background: var(--action, #383547);
                box-shadow: 0 4px 14px rgb(0 0 0 / 0.35);
            }

            .icon,
            .go {
                flex-shrink: 0;
                fill: none;
                stroke: currentColor;
                stroke-width: 2;
                stroke-linecap: round;
                stroke-linejoin: round;
                color: var(--muted);
            }

            .icon {
                width: 0.9rem;
                height: 0.9rem;
            }

            .go {
                width: 0.8rem;
                height: 0.8rem;
            }

            .name {
                min-width: 0;
                overflow: hidden;
                text-overflow: ellipsis;
                white-space: nowrap;
            }

            .badge {
                flex-shrink: 0;
                display: inline-flex;
                padding: 0.1rem 0.45rem;
                border-radius: 999px;
                background: color-mix(in oklab, var(--muted) 14%, transparent);
                color: var(--muted);
                font-size: 0.68rem;
                font-weight: 600;
                letter-spacing: 0.03em;
                text-transform: uppercase;
            }
        }
    }

    .attach-error {
        color: var(--danger, #d16969);
        font-size: 0.8rem;
        margin: 0.35rem 0 0;
    }

    .row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.5rem;
        margin-top: 0.35rem;
        min-height: 2.25rem;
    }

    .slot {
        display: flex;
        align-items: center;
        gap: 0.25rem;
        min-width: 0;
    }

    .add-wrap {
        position: relative;
        flex-shrink: 0;

        .add {
            display: grid;
            place-items: center;
            width: 2.25rem;
            height: 2.25rem;
            padding: 0;
            border: none;
            border-radius: 50%;
            background: none;
            color: var(--muted);
            cursor: pointer;

            &:hover {
                color: var(--text);
                background: var(--action, #383547);
            }
        }

        .add-menu {
            position: absolute;
            bottom: calc(100% + 0.4rem);
            left: 0;
            z-index: 12;
            min-width: 13rem;
            max-width: min(20rem, calc(100vw - 2rem));
            padding: 0.35rem;
            border: 1px solid var(--border);
            border-radius: 0.75rem;
            background: var(--raised);
            box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);
        }

        .menu-note {
            margin: 0;
            padding: 0.4rem 0.55rem;
            color: var(--muted);
            font-size: 0.8rem;
        }

        hr {
            border: none;
            border-top: 1px solid var(--border);
            margin: 0.3rem 0.35rem;
        }

        .menu-item {
            display: flex;
            align-items: center;
            gap: 0.5rem;
            width: 100%;
            padding: 0.45rem 0.55rem;
            border: none;
            border-radius: 0.5rem;
            background: none;
            color: var(--text);
            font: inherit;
            font-size: 0.86rem;
            text-align: left;
            cursor: pointer;

            &:hover,
            &:focus-visible,
            &.active {
                background: var(--hover);
            }

            .icon {
                flex-shrink: 0;
                width: 1rem;
                height: 1rem;
                fill: none;
                stroke: currentColor;
                stroke-width: 2;
                stroke-linecap: round;
                stroke-linejoin: round;
                color: var(--muted);
            }

            .menu-label {
                min-width: 0;
                overflow: hidden;
                text-overflow: ellipsis;
                white-space: nowrap;
            }

            .chev {
                flex-shrink: 0;
                width: 0.9rem;
                height: 0.9rem;
                margin-left: auto;
                fill: none;
                stroke: currentColor;
                stroke-width: 2;
                stroke-linecap: round;
                stroke-linejoin: round;
                color: var(--muted);
                transition: transform 0.12s ease;
            }

            &.active .chev {
                transform: rotate(90deg);
            }

            .check {
                flex-shrink: 0;
                width: 0.9rem;
                height: 0.9rem;
                margin-left: auto;
                color: var(--accent);
            }
        }

        .submenu {
            position: absolute;
            bottom: 0;
            left: calc(100% + 0.35rem);
            z-index: 13;
            min-width: 13rem;
            max-width: min(20rem, calc(100vw - 2rem));
            max-height: min(18rem, 50vh);
            overflow-y: auto;
            padding: 0.35rem;
            border: 1px solid var(--border);
            border-radius: 0.75rem;
            background: var(--raised);
            box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);
        }

        // Narrow windows and touch: the sideways flyout would land off-screen,
        // so the submenu opens as an inline list under its row instead.
        @media all and (max-width: variables.$l), (hover: none) {
            .submenu {
                position: static;
                min-width: 0;
                max-width: none;
                max-height: min(16rem, 40vh);
                margin: 0.1rem 0 0.1rem 0.6rem;
                padding: 0 0 0 0.45rem;
                border: none;
                border-left: 1px solid var(--border);
                border-radius: 0;
                background: none;
                box-shadow: none;
            }
        }
    }

    // Private toggle (hero composer only): a plain icon button like the
    // "+" button; active fills the lock body and lights the accent.
    .private {
        display: grid;
        place-items: center;
        width: 2.25rem;
        height: 2.25rem;
        padding: 0;
        border: none;
        border-radius: 50%;
        background: none;
        color: var(--muted);
        cursor: pointer;
        flex-shrink: 0;

        &:hover {
            color: var(--text);
            background: var(--action, #383547);
        }

        svg {
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
        }

        &.active {
            color: var(--accent);

            svg rect {
                fill: currentColor;
            }
        }
    }

    .send {
        flex-shrink: 0;
        // Fits the "Sending…" label while busy, a circle at rest
        min-width: 2.25rem;
        height: 2.25rem;
        padding: 0 0.6rem;
        border: none;
        border-radius: 999px;
        background: var(--accent);
        color: var(--text);
        font-size: 1rem;
        cursor: pointer;

        &:active:not(:disabled) {
            background: color-mix(in oklab, var(--accent) 80%, black);
        }

        &:disabled {
            opacity: 0.4;
            cursor: default;
        }
    }
}
</style>
