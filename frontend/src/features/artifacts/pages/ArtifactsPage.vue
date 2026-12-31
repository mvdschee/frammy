<template>
    <main class="artifacts-page">
        <div class="page-inner">
            <header class="page-header">
                <h1>{{ t("artifacts.libraryTitle") }}</h1>
                <div class="new-split">
                    <button class="new-design" :disabled="creating" @click="onNewArtifact('design')">
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M12 5v14M5 12h14" />
                        </svg>
                        <span>{{ t("artifacts.newDesign") }}</span>
                    </button>
                    <button
                        class="new-design split-toggle"
                        :disabled="creating"
                        :aria-label="t('artifacts.newArtifactMenu')"
                        aria-haspopup="menu"
                        :aria-expanded="newMenuOpen"
                        @click.stop="toggleNewMenu"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="m6 9 6 6 6-6" />
                        </svg>
                    </button>
                    <div
                        v-if="newMenuOpen"
                        class="new-menu"
                        role="menu"
                        @click.stop
                        @keydown.escape.stop="onNewMenuEscape"
                    >
                        <button role="menuitem" @click="onNewArtifact('design_system')">
                            {{ t("artifacts.newDesignSystem") }}
                        </button>
                    </div>
                </div>
            </header>

            <p v-if="loadFailed" class="failed" role="alert">{{ t("artifacts.loadFailed") }}</p>
            <p v-if="failedArtifact" class="failed" role="alert">
                <span>{{ t("artifacts.chatFailed") }}</span>
                <button @click="onRetry">{{ t("artifacts.retry") }}</button>
            </p>
            <p v-if="!loadFailed && artifacts.length === 0" class="empty">{{ t("artifacts.empty") }}</p>

            <ul v-if="artifacts.length > 0" class="grid">
                <li v-for="a in artifacts" :key="a.id" class="card">
                    <div class="thumb">
                        <iframe
                            v-if="previewOk[a.id]"
                            class="thumb-frame"
                            :src="previewUrl(a)"
                            sandbox="allow-scripts allow-forms allow-popups"
                            tabindex="-1"
                            aria-hidden="true"
                            loading="lazy"
                        ></iframe>
                        <div v-else class="thumb-placeholder" aria-hidden="true">
                            <svg class="icon" viewBox="0 0 24 24">
                                <rect x="3" y="3" width="18" height="18" rx="3" />
                                <path d="M3 9h18M9 21V9" />
                            </svg>
                            <span>{{ t("artifacts.previewEmpty") }}</span>
                        </div>
                        <button class="thumb-open" :aria-label="a.title" @click="onOpen(a)"></button>
                    </div>
                    <div class="card-body">
                        <div class="card-info">
                            <form v-if="editing === a.id" class="edit" @submit.prevent="submitRename(a.id)">
                                <input
                                    ref="renameInput"
                                    v-model="editValue"
                                    :placeholder="a.title"
                                    :aria-label="t('artifacts.rename')"
                                    @keyup.escape="editing = null"
                                    @blur="submitRename(a.id)"
                                />
                            </form>
                            <template v-else>
                                <button class="card-title" @click="onOpen(a)">{{ a.title }}</button>
                                <p class="meta">{{ t(kindLabel[a.kind]) }} · {{ formatDate(a.updated_at, lang) }}</p>
                            </template>
                        </div>
                        <div class="menu-wrap">
                            <button
                                class="menu"
                                :aria-label="t('artifacts.menu')"
                                :aria-expanded="menuOpen === a.id"
                                @click.stop="toggleMenu(a.id)"
                            >
                                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                    <circle cx="5" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                    <circle cx="12" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                    <circle cx="19" cy="12" r="1.6" style="fill: currentColor; stroke: none" />
                                </svg>
                            </button>
                            <div v-if="menuOpen === a.id" class="popup" @click.stop @keydown.escape.stop="onMenuEscape">
                                <button
                                    @click="
                                        onNewChat(a);
                                        menuOpen = null;
                                    "
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path d="M12 5v14M5 12h14" />
                                    </svg>
                                    {{ t("artifacts.newChat") }}
                                </button>
                                <button
                                    @click="
                                        openLinks(a);
                                        menuOpen = null;
                                    "
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7" />
                                        <path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" />
                                    </svg>
                                    {{ t("artifacts.links") }}
                                </button>
                                <button
                                    @click="
                                        startRename(a);
                                        menuOpen = null;
                                    "
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path d="M17 3a2.83 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z" />
                                    </svg>
                                    {{ t("artifacts.rename") }}
                                </button>
                                <button
                                    class="danger"
                                    @click="
                                        onDelete(a);
                                        menuOpen = null;
                                    "
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path
                                            d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2m3 0v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6h14zM10 11v6M14 11v6"
                                        />
                                    </svg>
                                    {{ t("artifacts.remove") }}
                                </button>
                            </div>
                        </div>
                    </div>
                </li>
            </ul>
        </div>
        <ArtifactLinkDialog
            v-model="linksOpen"
            :artifact-id="linksArtifact?.id ?? null"
            :artifact-title="linksArtifact?.title ?? ''"
            @changed="enqueue(loadArtifacts)"
        />
    </main>
</template>

<script lang="ts" setup>
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { t, useLang } from "@/i18n";
import { formatDate } from "@/shared/utils";
import { toastError, toastUndo } from "@/shared/composables/useToast";
import { useArtifactChat } from "@/shared/composables/useArtifactChat";
import ArtifactLinkDialog from "@/features/artifacts/components/ArtifactLinkDialog.vue";
import {
    createArtifact,
    deleteArtifact,
    listArtifacts,
    mintPreviewToken,
    restoreArtifacts,
    revokePreviewToken,
    updateArtifact,
} from "@/features/artifacts/api/artifacts";
import type { ArtifactKind, ArtifactListItem } from "@/features/artifacts/api/artifacts";

// The artifacts library: one card per artifact with a live preview thumbnail.
// Clicking a card opens its latest linked chat or starts a new one; the card
// menu starts a fresh chat, renames, or deletes the artifact (chats stay,
// unlinked). Delete is a soft delete with a 15-second undo toast; the server
// keeps the artifact for 24 hours before its purge.
const router = useRouter();
const lang = useLang();
const { openArtifact, startArtifactChat, refreshConversations } = useArtifactChat();

// The kind label each card's meta line shows.
const kindLabel: Record<ArtifactKind, string> = {
    design: "artifacts.kindDesign",
    design_system: "artifacts.kindDesignSystem",
};

const artifacts = ref<ArtifactListItem[]>([]);
const loadFailed = ref(false);
const creating = ref(false);
const failedArtifact = ref<ArtifactListItem | null>(null);
const menuOpen = ref<string | null>(null);
const newMenuOpen = ref(false);
const editing = ref<string | null>(null);
const editValue = ref("");
const renameInput = ref<HTMLInputElement | null>(null);
// Whether `index.html` exists: an empty folder would load the 404 body into
// the thumbnail, so a HEAD probe decides between the iframe and a placeholder.
const previewOk = ref<Record<string, boolean>>({});
const previewTokens = ref<Record<string, string>>({});
let pageMounted = false;
let operations: Promise<void> = Promise.resolve();

function enqueue(op: () => Promise<void>): void {
    operations = operations.then(op).catch(() => undefined);
}

async function revoke(id: string): Promise<void> {
    try {
        await revokePreviewToken(id);
    } catch {
        // Best effort: the token also expires shortly anyway.
    }
}

function previewUrl(artifact: ArtifactListItem): string {
    const token = previewTokens.value[artifact.id] ?? "";
    return `/api/v1/artifacts/${artifact.id}/preview/${encodeURIComponent(token)}/index.html?t=${encodeURIComponent(artifact.updated_at)}`;
}

// Serialized with the hide/unmount revokes so ordering can never leave a
// stale token live or kill a newer one.
function checkPreview(artifact: ArtifactListItem): void {
    enqueue(async () => {
        let ok = false;
        let token = "";
        try {
            // The preview route is authenticated by the path token, so mint
            // one before probing or loading the frame.
            token = await mintPreviewToken(artifact.id);
            if (!pageMounted || document.visibilityState === "hidden") {
                await revoke(artifact.id);
                return;
            }
            previewTokens.value = { ...previewTokens.value, [artifact.id]: token };
            const res = await fetch(previewUrl(artifact), { method: "HEAD", credentials: "same-origin" });
            ok = res.ok;
        } catch {
            ok = false;
        }
        if (!pageMounted) {
            if (token) await revoke(artifact.id);
            return;
        }
        if (!ok) {
            // Nothing is displayed for an empty/failed artifact, so don't
            // leave its token live.
            await revoke(artifact.id);
            const tokens = { ...previewTokens.value };
            delete tokens[artifact.id];
            previewTokens.value = tokens;
        }
        previewOk.value = { ...previewOk.value, [artifact.id]: ok };
    });
}

function revokeAllPreviewTokens(): void {
    enqueue(async () => {
        for (const id of Object.keys(previewTokens.value)) {
            await revoke(id);
        }
    });
}

// Leaving the library or backgrounding the tab revokes the live tokens;
// returning mints fresh ones and refreshes the thumbnails.
function onVisibility(): void {
    if (document.visibilityState === "hidden") {
        enqueue(async () => {
            for (const artifact of artifacts.value) await revoke(artifact.id);
        });
    } else {
        for (const artifact of artifacts.value) checkPreview(artifact);
    }
}

async function loadArtifacts(): Promise<void> {
    loadFailed.value = false;
    try {
        artifacts.value = await listArtifacts();
        if (!pageMounted) return;
        for (const artifact of artifacts.value) checkPreview(artifact);
    } catch {
        loadFailed.value = true;
    }
}

function rememberConversation(artifactId: string, conversationId: string): void {
    artifacts.value = artifacts.value.map((a) =>
        a.id === artifactId ? { ...a, latest_conversation_id: conversationId } : a,
    );
}

function toggleNewMenu(): void {
    newMenuOpen.value = !newMenuOpen.value;
}

function onNewMenuEscape(event: KeyboardEvent): void {
    (event.currentTarget as HTMLElement).closest(".new-split")?.querySelector<HTMLElement>(".split-toggle")?.focus();
    newMenuOpen.value = false;
}

async function onNewArtifact(kind: ArtifactKind): Promise<void> {
    if (creating.value) return;
    creating.value = true;
    newMenuOpen.value = false;
    failedArtifact.value = null;
    const titleKey = kind === "design" ? "artifacts.defaultTitle" : "artifacts.defaultDesignSystemTitle";
    try {
        const artifact = await createArtifact({ title: t(titleKey), kind });
        const item: ArtifactListItem = { ...artifact, latest_conversation_id: null };
        artifacts.value = [item, ...artifacts.value];
        previewOk.value = { ...previewOk.value, [item.id]: false };
        await onOpen(item);
    } catch {
        toastError("artifacts.createFailed");
    } finally {
        creating.value = false;
    }
}

async function onOpen(artifact: ArtifactListItem): Promise<void> {
    failedArtifact.value = null;
    const conversationId = await openArtifact(artifact);
    if (!conversationId) {
        failedArtifact.value = artifact;
        return;
    }
    rememberConversation(artifact.id, conversationId);
    void router.push(`/chat/${conversationId}`);
}

async function onRetry(): Promise<void> {
    const artifact = failedArtifact.value;
    if (artifact) await onOpen(artifact);
}

// The menu's "New chat": always a fresh linked chat, even when older ones exist.
async function onNewChat(artifact: ArtifactListItem): Promise<void> {
    failedArtifact.value = null;
    const conversationId = await startArtifactChat(artifact);
    if (!conversationId) {
        failedArtifact.value = artifact;
        return;
    }
    rememberConversation(artifact.id, conversationId);
    void router.push(`/chat/${conversationId}`);
}

function toggleMenu(id: string): void {
    menuOpen.value = menuOpen.value === id ? null : id;
}

function onMenuEscape(event: KeyboardEvent): void {
    const wrap = (event.currentTarget as HTMLElement).closest(".menu-wrap");
    wrap?.querySelector<HTMLElement>(".menu")?.focus();
    menuOpen.value = null;
}

function startRename(artifact: ArtifactListItem): void {
    editValue.value = artifact.title;
    editing.value = artifact.id;
}

// The card menu's "Linked artifacts…": opens the link dialog for the card.
const linksOpen = ref(false);
const linksArtifact = ref<ArtifactListItem | null>(null);

function openLinks(artifact: ArtifactListItem): void {
    linksArtifact.value = artifact;
    linksOpen.value = true;
}

function submitRename(id: string): void {
    if (editing.value !== id) return;
    editing.value = null;
    const title = editValue.value.trim();
    if (!title) return;
    const current = artifacts.value.find((a) => a.id === id);
    if (current?.title === title) return;
    updateArtifact(id, { title })
        .then((updated) => {
            const merged = { ...current, ...updated };
            artifacts.value = artifacts.value.map((a) => (a.id === id ? merged : a));
            checkPreview(merged);
        })
        .catch(() => toastError("artifacts.renameFailed"));
}

async function onDelete(artifact: ArtifactListItem): Promise<void> {
    try {
        await deleteArtifact(artifact.id);
        artifacts.value = artifacts.value.filter((a) => a.id !== artifact.id);
        const tokens = { ...previewTokens.value };
        delete tokens[artifact.id];
        previewTokens.value = tokens;
        const okMap = { ...previewOk.value };
        delete okMap[artifact.id];
        previewOk.value = okMap;
        if (failedArtifact.value?.id === artifact.id) failedArtifact.value = null;
        // The server unlinks the artifact's chats; refresh so their local
        // artifact_id clears (the chats themselves stay).
        void refreshConversations();
        // The toast offers the undo for 15 seconds; the server keeps the
        // artifact for 24 hours (the purge job's retention).
        toastUndo(t("artifacts.deleted"), "common.undo", () => {
            void restoreAndReinsert(artifact);
        });
    } catch {
        toastError("artifacts.deleteFailed");
    }
}

/** The undo half of a delete: restore on the server, re-insert the card. */
async function restoreAndReinsert(removed: ArtifactListItem): Promise<void> {
    try {
        await restoreArtifacts([removed.id]);
        // The list order is the server's `updated_at DESC`; a deleted
        // artifact kept its timestamp, so this puts it back in place.
        artifacts.value = [...artifacts.value, removed].sort((a, b) => b.updated_at.localeCompare(a.updated_at));
        checkPreview(removed);
    } catch {
        toastError("artifacts.restoreFailed");
    }
}

watch(editing, () => nextTick(() => renameInput.value?.focus()));

function closeMenus(event: MouseEvent): void {
    if (!(event.target as HTMLElement).closest(".menu-wrap")) menuOpen.value = null;
    if (!(event.target as HTMLElement).closest(".new-split")) newMenuOpen.value = false;
}

onMounted(() => {
    pageMounted = true;
    document.addEventListener("click", closeMenus);
    document.addEventListener("visibilitychange", onVisibility);
    void loadArtifacts();
});
onUnmounted(() => {
    pageMounted = false;
    document.removeEventListener("click", closeMenus);
    document.removeEventListener("visibilitychange", onVisibility);
    revokeAllPreviewTokens();
});
</script>

<style lang="scss" scoped>
.artifacts-page {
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

.new-split {
    position: relative;
    display: inline-flex;

    > .new-design:not(.split-toggle) {
        border-radius: 0.5rem 0 0 0.5rem;
    }
}

.new-design {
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

// The dropdown half of the split button: same face as the main button,
// separated by a hairline so the two halves read as one control.
.split-toggle {
    padding: 0.55rem 0.55rem;
    border-left: 1px solid color-mix(in oklab, var(--accent) 70%, black);
    border-radius: 0 0.5rem 0.5rem 0;

    &:hover {
        background: color-mix(in oklab, var(--accent) 85%, black);
    }
}

.new-menu {
    position: absolute;
    top: 100%;
    right: 0;
    z-index: 10;
    min-width: 12rem;
    margin-top: 0.3rem;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    box-shadow: 0 4px 12px rgb(0 0 0 / 0.25);
    overflow: hidden;

    button {
        display: block;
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
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0.55rem 0.7rem;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    border-radius: 0.5rem;
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    color: var(--danger);
    font-size: 0.85rem;

    button {
        padding: 0;
        border: none;
        background: none;
        color: var(--hz-2);
        cursor: pointer;
        font: inherit;
        text-decoration: underline;
    }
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

// No overflow: hidden here: the card menu popup extends below the card.
.card {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--raised);
    transition: border-color 0.15s;

    &:hover {
        border-color: color-mix(in oklab, var(--accent) 55%, var(--border));
    }
}

.thumb {
    position: relative;
    aspect-ratio: 16 / 10;
    overflow: hidden;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    border-radius: 0.75rem 0.75rem 0 0;
}

.thumb-placeholder {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.4rem;
    color: var(--muted);
    font-size: 0.8rem;

    .icon {
        width: 1.4rem;
        height: 1.4rem;
    }
}

// A desktop-sized viewport scaled down to a thumbnail; pointer events stay off
// so clicks fall through to the overlay button.
.thumb-frame {
    position: absolute;
    top: 0;
    left: 0;
    width: 400%;
    height: 400%;
    border: none;
    background: #fff;
    transform: scale(0.25);
    transform-origin: top left;
    pointer-events: none;
}

.thumb-open {
    position: absolute;
    inset: 0;
    z-index: 1;
    border: none;
    background: none;
    cursor: pointer;
}

.card-body {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.7rem 0.5rem 0.8rem 0.8rem;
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

.meta {
    margin: 0.2rem 0 0;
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
