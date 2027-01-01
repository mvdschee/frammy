<template>
    <div
        ref="pageEl"
        class="chat-page"
        @dragenter.prevent="onDragEnter"
        @dragover.prevent
        @dragleave.prevent="onDragLeave"
        @drop.prevent="onDrop"
    >
        <Lightbox />
        <!-- Empty state: greeting + first message, no conversation yet -->
        <main v-if="!activeId" class="hero" :class="{ 'is-private': pendingPrivate }">
            <Horizon :key="pendingPrivate ? 'private' : 'default'" class="hero-horizon" :depth="0.55">
                <h1 class="greeting">{{ greeting }}</h1>
                <p v-if="pendingPrivate" class="private-note" :class="{ warn: heroKeepsData }" role="note">
                    <svg v-if="!heroKeepsData" class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <rect x="3" y="11" width="18" height="11" rx="2" />
                        <path d="M7 11V7a5 5 0 0 1 10 0v4" />
                    </svg>
                    <svg v-else class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <circle cx="12" cy="12" r="9" />
                        <path d="M12 7.5v5.5" />
                        <path d="M12 16.5h.01" />
                    </svg>
                    {{
                        heroKeepsData
                            ? t("chat.privateNoteNoZdr").replace("{provider}", heroModel.provider)
                            : t("chat.privateNote")
                    }}
                </p>
                <div class="composer-wrap">
                    <Composer
                        :busy="stream.active"
                        :dragging-files="draggingFiles"
                        :artifact-id="pendingArtifact?.id ?? null"
                        allow-artifact
                        @send="startConversation"
                    />
                    <div class="under-row">
                        <p class="disclaimer">{{ t("chat.disclaimer") }}</p>
                        <ModelPicker :selection="heroModel" @change="onHeroModelChange" />
                    </div>
                </div>
            </Horizon>
        </main>

        <!-- Active chat: top bar, messages, bottom composer -->
        <main
            v-else
            ref="threadEl"
            class="thread"
            :class="{
                'is-private': activeConversation?.private,
                'mobile-hidden': studioOpen && mobileView === 'preview',
            }"
        >
            <header class="topbar">
                <span class="title">{{ activeConversation?.title || activeConversation?.model }}</span>
                <router-link v-if="projectId" class="project-chip" :to="`/projects/${projectId}`">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                    </svg>
                    <span>{{ projectName }}</span>
                </router-link>
                <div v-if="studioOpen" class="studio-controls">
                    <button
                        type="button"
                        class="studio-collapse"
                        :aria-label="previewClosed ? t('artifacts.showPreview') : t('artifacts.hidePreview')"
                        :title="previewClosed ? t('artifacts.showPreview') : t('artifacts.hidePreview')"
                        @click="previewClosed = !previewClosed"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <rect x="3" y="3" width="18" height="18" rx="3" />
                            <path d="M3 9h18M9 21V9" />
                        </svg>
                    </button>
                    <div class="studio-toggle">
                        <button
                            type="button"
                            :class="{ active: mobileView === 'chat' }"
                            :aria-pressed="mobileView === 'chat'"
                            @click="mobileView = 'chat'"
                        >
                            {{ t("chat.viewChat") }}
                        </button>
                        <button
                            type="button"
                            :class="{ active: mobileView === 'preview' }"
                            :aria-pressed="mobileView === 'preview'"
                            @click="openMobilePreview"
                        >
                            {{ t("chat.viewPreview") }}
                        </button>
                    </div>
                </div>
            </header>

            <div
                ref="scrollEl"
                class="scroll"
                @scroll.passive="onScroll"
                @wheel.passive="pauseFollow"
                @touchstart.passive="pauseFollow"
            >
                <div class="thread-inner">
                    <MessageList
                        :messages="messages"
                        :conversation-id="activeId ?? ''"
                        :live="stream.rounds"
                        :compaction="compactionStatus?.latest ?? null"
                    />

                    <p v-if="messages.length === 0 && stream.rounds.length === 0" class="empty">
                        {{ t("chat.emptyConversation") }}
                    </p>
                </div>
            </div>

            <Transition name="jump">
                <button v-if="!nearBottom" class="jump-down" :aria-label="t('chat.jumpToLatest')" @click="jumpDown">
                    <svg
                        xmlns="http://www.w3.org/2000/svg"
                        width="16"
                        height="16"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        aria-hidden="true"
                    >
                        <path d="m6 9 6 6 6-6" />
                    </svg>
                </button>
            </Transition>

            <div ref="composerEl" class="composer-wrap">
                <!-- Shown once the server's estimate crosses the compaction
                     threshold (50% of the model's context window) or the
                     hard cap; the donut is the share of the window the next
                     send would carry. -->
                <div v-if="compactionStatus?.suggested || compactionStatus?.hard_capped" class="composer-actions">
                    <CompactButton
                        :status="compactionStatus"
                        :disabled="stream.active || compacting"
                        @compact="onCompact"
                    />
                </div>
                <p v-if="stream.reconnecting" class="reconnecting">{{ t("chat.reconnecting") }}</p>
                <!-- The send gate: the next send would exceed the hard cap;
                     compaction is required before the composer unlocks. -->
                <p v-if="compactionStatus?.hard_capped" role="status" class="reconnecting">
                    {{ t("chat.contextFull") }}
                </p>
                <p v-if="error" role="alert" class="error">
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <circle cx="12" cy="12" r="9" />
                        <path d="M12 7.5v5.5" />
                        <path d="M12 16.5h.01" />
                    </svg>
                    <span class="body">
                        {{ t(error) }}
                        <span v-if="errorDetail" class="error-detail">{{ errorDetail }}</span>
                        <button @click="send(lastContent)">{{ t("chat.tryAgain") }}</button>
                    </span>
                </p>
                <Composer
                    :busy="stream.active"
                    :locked="compactionStatus?.hard_capped ?? false"
                    :dragging-files="draggingFiles"
                    :artifact-id="artifactId"
                    :is-private="activeConversation?.private ?? false"
                    :private-note="threadPrivateNote"
                    @send="onSend"
                />
                <div class="under-row">
                    <p class="disclaimer">{{ t("chat.disclaimer") }}</p>
                    <ModelPicker :conversation="activeConversation" @change="onModelChange" />
                </div>
            </div>
        </main>

        <aside
            v-if="studioOpen"
            ref="previewEl"
            class="studio-panel"
            :class="{ 'mobile-hidden': mobileView === 'chat', 'preview-closed': previewClosed }"
            :style="previewStyle"
        >
            <ArtifactPreview
                v-if="showArtifactPreview && artifactId"
                :artifact-id="artifactId"
                :title="artifactTitle"
                :kind="artifactKind"
                :messages="messages"
                :rounds="stream.rounds"
                :streaming="stream.active"
                :active="previewVisible"
                @close="onPreviewClose"
            />
            <FilePreview
                v-else-if="filePreviewVisible && filePreviewTarget"
                :conversation-id="filePreviewTarget.conversationId"
                :path="filePreviewTarget.path"
                @close="onFilePreviewClose"
            />
            <div
                class="studio-grip"
                role="separator"
                aria-orientation="vertical"
                tabindex="0"
                :aria-label="t('artifacts.resizePreview')"
                :aria-valuemin="PREVIEW_MIN"
                :aria-valuemax="previewMax"
                :aria-valuenow="previewWidth ?? undefined"
                @pointerdown="onGripDown"
                @pointermove="onGripMove"
                @pointerup="onGripUp"
                @pointercancel="onGripUp"
                @keydown="onGripKey"
            ></div>
        </aside>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import ModelPicker from "@/shared/components/ModelPicker.vue";
import CompactButton from "@/features/chat/components/CompactButton.vue";
import ArtifactPreview from "@/features/chat/components/ArtifactPreview.vue";
import { getArtifact, type ArtifactKind } from "@/features/artifacts/api/artifacts";
import { useSettings, type ModelSettings } from "@/features/settings/api/userSettings";
import { useProjects } from "@/features/projects/composables/useProjects";
import Composer from "../components/Composer.vue";
import Lightbox from "../components/Lightbox.vue";
import MessageList from "../components/MessageList.vue";
import FilePreview from "../components/FilePreview.vue";
import { useFilePreview } from "../composables/useFilePreview";
import { useChat } from "@/features/chat/composables/useChat";
import { useAuth } from "@/features/auth/composables/useAuth";
import Horizon from "@/shared/components/Horizon.vue";
import { providerKeepsData } from "@/features/settings/api/userSettings";
import { BREAKPOINTS } from "@/shared/config/breakpoints";
import { t } from "@/i18n";

const {
    activeId,
    activeConversation,
    messages,
    stream,
    error,
    errorDetail,
    compactionStatus,
    pendingArtifact,
    pendingGroup,
    pendingProject,
    pendingModel,
    pendingPrivate,
    create,
    select,
    newChat,
    send,
    updateModel,
    compact,
    attach,
} = useChat();
const { provider, model, effort } = useSettings();
const { projects } = useProjects();

// Disables the button for the click's duration so a double-click cannot
// start two compaction runs.
const compacting = ref(false);
async function onCompact(): Promise<void> {
    if (!activeId.value || compacting.value) return;
    compacting.value = true;
    try {
        await compact(activeId.value);
    } finally {
        compacting.value = false;
    }
}

// The active conversation lives in the URL (/chat/:id): a refresh or a
// shared link reopens the same chat, and the deep link picks the in-flight
// reply back up through attach-on-open.
const route = useRoute();
const router = useRouter();

watch(
    () => route.params.id,
    (id) => {
        if (typeof id === "string" && id && id !== activeId.value) void select(id);
        else if (!id && activeId.value) newChat();
    },
    { immediate: true },
);

// Sidebar picks and new conversations change activeId directly; keep the
// URL in step so refreshes land in the same place.
watch(activeId, (id) => {
    const target = id ? `/chat/${id}` : "/";
    if (route.path !== target) void router.replace(target);
});

const lastContent = ref("");

const { me } = useAuth();

// Studio mode: a chat linked to an artifact shows the thread beside the live
// preview. The divider is dragged like the sidebar grip; on narrow screens a
// toggle swaps between chat and preview instead.
const pageEl = ref<HTMLElement | null>(null);
const previewEl = ref<HTMLElement | null>(null);
const artifactId = computed(() => activeConversation.value?.artifact_id ?? null);
const projectId = computed(() => activeConversation.value?.project_id ?? null);
const projectName = computed(() => {
    const project = projects.value.find((p) => p.id === projectId.value);
    return project?.title ?? t("projects.projectFallback");
});
const artifactTitle = ref("");
const artifactKind = ref<ArtifactKind | null>(null);
const mobileView = ref<"chat" | "preview">("chat");
const previewClosed = ref(false);

// A shared HTML/SVG file card opens its live preview in this same side panel
// (resizable with the grip like the artifact studio). An artifact-linked chat
// hides its own studio preview while the file preview is open.
const { current: filePreviewTarget, close: closeFilePreview } = useFilePreview();
const studioOpen = computed(() => artifactId.value !== null || filePreviewTarget.value !== null);
const showArtifactPreview = computed(() => artifactId.value !== null && filePreviewTarget.value === null);

// Opening a file preview re-reveals the panel; on narrow screens it swaps to
// the preview view directly (the card click already expressed that intent).
// Switching chats closes it so a stale conversation's file is not shown.
watch(filePreviewTarget, (target) => {
    if (target) {
        previewClosed.value = false;
        mobileView.value = "preview";
    }
});

function onFilePreviewClose(): void {
    closeFilePreview();
    mobileView.value = "chat";
}
watch(activeId, () => {
    if (filePreviewTarget.value) closeFilePreview();
});

// Mirrors the narrow/wide CSS breakpoint so the preview knows when it is
// actually on screen: hiding it revokes its preview token.
const narrowQuery = window.matchMedia(`(max-width: ${BREAKPOINTS.l}px)`);
const narrow = ref(narrowQuery.matches);
function onNarrowChange(event: MediaQueryListEvent): void {
    narrow.value = event.matches;
}
const previewVisible = computed(
    () => artifactId.value !== null && !previewClosed.value && (!narrow.value || mobileView.value === "preview"),
);
const filePreviewVisible = computed(
    () => filePreviewTarget.value !== null && !previewClosed.value && (!narrow.value || mobileView.value === "preview"),
);

const PREVIEW_MIN = 320;
const THREAD_MIN = 320;
const previewWidth = ref<number | null>(null);
const pageWidth = ref(0);
const previewMax = computed(() => Math.max(PREVIEW_MIN, pageWidth.value - THREAD_MIN));
const drag = ref<{ startX: number; startWidth: number } | null>(null);

const previewStyle = computed(() => (previewWidth.value ? { "--studio-width": `${previewWidth.value}px` } : undefined));

// The preview header's title and the preview's entry point (a design system
// loads the stitched studio document) come from the artifact; a failed lookup
// falls back to a neutral label.
async function refreshArtifact(id: string): Promise<void> {
    try {
        const artifact = await getArtifact(id);
        if (artifactId.value === id) {
            artifactTitle.value = artifact.title;
            artifactKind.value = artifact.kind;
        }
    } catch {
        if (artifactId.value === id) artifactTitle.value = t("artifacts.artifactFallback");
    }
}

watch(
    artifactId,
    (id) => {
        mobileView.value = "chat";
        previewClosed.value = false;
        artifactTitle.value = "";
        artifactKind.value = null;
        if (id) void refreshArtifact(id);
    },
    { immediate: true },
);

// The first linked chat's generated title also names the artifact, so a
// conversation title update refreshes the preview header.
watch(
    () => activeConversation.value?.title ?? null,
    (title) => {
        const id = artifactId.value;
        if (title && id) void refreshArtifact(id);
    },
);

function clampPreview(value: number): number {
    return Math.min(previewMax.value, Math.max(PREVIEW_MIN, value));
}

function onPreviewClose(): void {
    previewClosed.value = true;
    mobileView.value = "chat";
}

function openMobilePreview(): void {
    previewClosed.value = false;
    mobileView.value = "preview";
}

function currentPreviewWidth(): number {
    return previewWidth.value ?? previewEl.value?.offsetWidth ?? 480;
}

function onGripDown(event: PointerEvent): void {
    drag.value = { startX: event.clientX, startWidth: currentPreviewWidth() };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    document.body.style.userSelect = "none";
}

function onGripMove(event: PointerEvent): void {
    if (!drag.value) return;
    previewWidth.value = clampPreview(drag.value.startWidth - (event.clientX - drag.value.startX));
}

function onGripUp(event: PointerEvent): void {
    if (!drag.value) return;
    drag.value = null;
    document.body.style.userSelect = "";
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
}

function onGripKey(event: KeyboardEvent): void {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    const delta = event.key === "ArrowLeft" ? 16 : -16;
    previewWidth.value = clampPreview(currentPreviewWidth() + delta);
}

// Dropping files anywhere on the chat page attaches them to the draft; the
// composers show a drop overlay while a file drag is over the page.
const dragDepth = ref(0);
const draggingFiles = computed(() => dragDepth.value > 0);

function hasDragFiles(event: DragEvent): boolean {
    return Array.from(event.dataTransfer?.types ?? []).includes("Files");
}

function onDragEnter(event: DragEvent): void {
    if (hasDragFiles(event)) dragDepth.value += 1;
}

function onDragLeave(event: DragEvent): void {
    if (dragDepth.value === 0) return;
    const next = event.relatedTarget as Node | null;
    if (!next || !(event.currentTarget as HTMLElement).contains(next)) {
        dragDepth.value = 0;
        return;
    }
    dragDepth.value = Math.max(0, dragDepth.value - 1);
}

function onDrop(event: DragEvent): void {
    dragDepth.value = 0;
    const files = Array.from(event.dataTransfer?.files ?? []);
    if (files.length) attach(files);
}

const threadEl = ref<HTMLElement | null>(null);
const composerEl = ref<HTMLElement | null>(null);
let composerRO: ResizeObserver | null = null;

// The studio width follows the page width (the sidebar or a window resize
// changes it): the chat keeps at least THREAD_MIN and the preview follows its
// current width down when the page shrinks.
let pageRO: ResizeObserver | null = null;
watch(pageEl, (el) => {
    pageRO?.disconnect();
    pageRO = null;
    if (!el) return;
    pageRO = new ResizeObserver(() => {
        pageWidth.value = el.offsetWidth;
        if (previewWidth.value !== null) previewWidth.value = clampPreview(previewWidth.value);
    });
    pageRO.observe(el);
    pageWidth.value = el.offsetWidth;
});

// The composer overlays the list, so the list keeps the composer's height
// as bottom padding and the last message can scroll clear of it.
watch(composerEl, (el) => {
    composerRO?.disconnect();
    composerRO = null;
    if (!el || !threadEl.value) return;
    const sync = () => threadEl.value?.style.setProperty("--composer-h", `${el.offsetHeight}px`);
    composerRO = new ResizeObserver(sync);
    composerRO.observe(el);
    sync();
});

onMounted(() => narrowQuery.addEventListener("change", onNarrowChange));

onUnmounted(() => {
    composerRO?.disconnect();
    pageRO?.disconnect();
    narrowQuery.removeEventListener("change", onNarrowChange);
});

// Auto-scroll: the view follows new stream content (reasoning, deltas, tool
// calls) until the user signals intent — any touch or wheel pauses it
// immediately, because on touch devices the near-bottom window fits inside a
// single thumb-flick and the incoming deltas would win that race. Scrolling
// back down to the bottom, the jump button, or a new send resumes following.
const scrollEl = ref<HTMLElement | null>(null);
const nearBottom = ref(true);
const follow = ref(true);

function onScroll(): void {
    const el = scrollEl.value;
    if (!el) return;
    const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
    nearBottom.value = distance < 120;
    // Only reaching the very bottom resumes following: the near-bottom band
    // above would immediately re-pin after a small wheel up, pulling the
    // view back down while the reply streams.
    if (distance <= 2) follow.value = true;
}

function pauseFollow(): void {
    follow.value = false;
}

function jumpDown(): void {
    const el = scrollEl.value;
    if (!el) return;
    el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
}

watch(
    () => [
        messages.value.length,
        stream.value.rounds.map((round) => [round.text.length, round.reasoning.length, round.toolCalls.length]),
    ],
    () => {
        const el = scrollEl.value;
        if (!el || !follow.value) return;
        el.scrollTop = el.scrollHeight;
    },
    { flush: "post" },
);

// A new send always resumes the follow.
watch(
    () => stream.value.active,
    (active) => {
        if (!active) return;
        follow.value = true;
        nearBottom.value = true;
        const el = scrollEl.value;
        if (el) el.scrollTop = el.scrollHeight;
    },
);

const greeting = computed(() => {
    const hour = new Date().getHours();
    const keys = [
        "chat.greetingMorning",
        "chat.greetingMidday",
        "chat.greetingAfternoon",
        "chat.greetingGolden",
        "chat.greetingEvening",
        "chat.greetingNight",
        "chat.greetingLateNight",
    ];
    const base = t(keys[Math.floor((hour / 24) * keys.length)]);
    const name = me.value?.name?.trim();
    return name ? (base.endsWith("?") ? `${base} ${name}` : `${base}, ${name}`) : base;
});

// The model the next chat starts on: the hero pick while one is set, else the
// account default. Picking here stays with this chat — it is never written to
// the settings document.
const heroModel = computed<ModelSettings>(() => {
    if (pendingModel.value) return pendingModel.value;
    return { provider: provider.value, model: model.value, effort: effort.value };
});

// Private mode is only as strong as the provider: the hero banner warns red
// while the hero's provider is flagged as keeping request data.
const heroKeepsData = computed(() => pendingPrivate.value && providerKeepsData(heroModel.value.provider));

// The private note for an already-created chat, shown as the composer lock
// badge's tooltip: the same text the hero banner shows, or the red warning
// when the chat's provider is flagged as keeping request data.
const threadPrivateNote = computed(() => {
    const conversation = activeConversation.value;
    if (!conversation?.private) return "";
    return providerKeepsData(conversation.provider)
        ? t("chat.privateNoteNoZdr").replace("{provider}", conversation.provider)
        : t("chat.privateNote");
});

function onHeroModelChange(next: ModelSettings): void {
    pendingModel.value = next;
}

// First message typed into the hero composer: create the conversation with
// the hero pick (falling back to the account default) and the picked
// artifact, if any, then send the message into it.
async function startConversation(content: string): Promise<void> {
    lastContent.value = content;
    const model = heroModel.value;
    await create(
        model.provider,
        model.model,
        model.effort,
        pendingArtifact.value?.id,
        pendingGroup.value?.id,
        pendingProject.value?.id,
        pendingPrivate.value,
    );
    if (activeId.value) send(content);
}

function onSend(content: string): void {
    lastContent.value = content;
    send(content);
}

// Model or effort switch mid-conversation: persisted on the conversation.
async function onModelChange(next: { provider: string; model: string; effort: string }): Promise<void> {
    if (!activeId.value) return;
    try {
        await updateModel(activeId.value, next);
    } catch {
        error.value = "chat.updateFailed";
    }
}
</script>

<style lang="scss" scoped>
.chat-page {
    flex: 1;
    display: flex;
    min-width: 0;
}

.hero {
    flex: 1;
    display: flex;
    min-width: 0;

    // Private pending: the hero reads gray instead of violet — the horizon
    // ramp and accent are overridden for this page only. The Horizon is
    // keyed on the mode so it repaints with the overridden vars.
    &.is-private {
        --hz-1: #f2f2f0;
        --hz-2: #d8d8d8;
        --hz-3: #b0b0b0;
        --hz-4: #8a8a8a;
        --hz-5: #474747;
        --hz-6: #232323;
        --accent: #8a8a8a;
    }
}

// The banner shown while the next chat is marked private.
.private-note {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0 0 1rem;
    padding: 0.45rem 0.6rem;
    color: var(--muted);
    font-size: 0.85rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    background: color-mix(in oklab, var(--raised) 60%, transparent);

    .icon {
        flex-shrink: 0;
        width: 1rem;
        height: 1rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    // The provider keeps request data: private mode cannot deliver what it
    // promises, so the note reads as a warning instead.
    &.warn {
        color: var(--danger);
        border-color: color-mix(in srgb, var(--danger) 40%, transparent);
        background: color-mix(in srgb, var(--danger) 10%, transparent);
    }
}

.hero-horizon {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 0 1rem;

    // Small windows: centered again, but clear of the notch and home indicator.
    @media all and (max-width: variables.$m) {
        padding-top: env(safe-area-inset-top, 0px);
        padding-bottom: calc(0.75rem + min(env(safe-area-inset-bottom, 0px), 1rem));
    }
}

.greeting {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.2rem;
    margin-bottom: 1.6rem;

    @media all and (max-width: variables.$s) {
        font-size: 1.8rem;
    }
}

.thread {
    position: relative;
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;

    // Private chats keep the gray theme: the accent goes gray for the whole
    // thread so the composer and controls read as private, not purple.
    &.is-private {
        --accent: #8a8a8a;
    }
}

.studio-panel {
    position: relative;
    display: flex;
    flex: 0 0 auto;
    width: var(--studio-width, 46%);
    min-width: 0;
    min-height: 0;
    border-left: 1px solid var(--border);

    :deep(.artifact-preview) {
        flex: 1;
        min-width: 0;
    }
}

.studio-controls {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-shrink: 0;
}

.studio-collapse {
    display: none;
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

    .icon {
        width: 1rem;
        height: 1rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

.studio-grip {
    position: absolute;
    top: 0;
    left: -0.25rem;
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

.studio-toggle {
    display: none;
    flex-shrink: 0;
    gap: 0.15rem;
    padding: 0.2rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--raised);

    button {
        padding: 0.3rem 0.75rem;
        border: none;
        border-radius: 999px;
        background: none;
        color: var(--muted);
        font: inherit;
        font-size: 0.78rem;
        cursor: pointer;

        &.active {
            background: var(--action);
            color: var(--text);
        }
    }
}

// Narrow screens: one panel at a time, swapped by the topbar toggle; the
// drag divider is desktop-only.
@media all and (max-width: variables.$l) {
    .studio-toggle {
        display: flex;
    }

    .studio-panel {
        flex: 1 1 auto;
        width: auto;
        border-left: none;

        .studio-grip {
            display: none;
        }
    }

    .thread.mobile-hidden,
    .studio-panel.mobile-hidden {
        display: none;
    }
}

// Wide screens: the topbar button collapses the preview panel to give the
// chat the full width (the header's own close button does the same).
@media all and (min-width: variables.$l + 0.02px) {
    .studio-collapse {
        display: grid;
    }

    .studio-panel.preview-closed {
        display: none;
    }
}

.topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.9rem 1.4rem;
    border-bottom: 1px solid var(--border);

    .title {
        font-weight: 600;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .project-chip {
        display: inline-flex;
        align-items: center;
        gap: 0.35rem;
        flex-shrink: 0;
        max-width: 12rem;
        padding: 0.25rem 0.55rem;
        border: 1px solid var(--border);
        border-radius: 999px;
        color: var(--muted);
        font-size: 0.8rem;
        text-decoration: none;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }

        .icon {
            width: 0.9rem;
            height: 0.9rem;
            flex-shrink: 0;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
        }

        span {
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }
    }

    .model {
        font-size: 0.8rem;
        color: var(--muted);
        flex-shrink: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    // Narrow screens: clear the fixed drawer toggle, title centered with it.
    // Safe-area buffer on top: viewport-fit=cover puts the page under the
    // notch (browser and PWA alike), so the title needs to sit below it.
    @media all and (max-width: variables.$m) {
        align-items: center;
        min-height: calc(4.25rem + env(safe-area-inset-top, 0px));
        padding: calc(0.75rem + env(safe-area-inset-top, 0px)) 1rem 0.75rem
            calc(4.25rem + env(safe-area-inset-left, 0px));
    }
}

// Desktop with the sidebar collapsed away: the reveal toggle floats in the
// top-left, so the title clears it and sits centered on the toggle's row.
@media all and (min-width: variables.$m + 0.02px) {
    :global(.layout.sidebar-hidden .topbar) {
        min-height: 4.75rem;
        padding: 1rem 1.4rem;
        padding-left: max(calc(3.5rem + max(1.25rem, env(safe-area-inset-left, 0px))), calc((100% - 52rem) / 2 + 1rem));
        padding-top: calc(1rem + env(safe-area-inset-top, 0px));
    }
}

.scroll {
    flex: 1;
    overflow-y: auto;
    // Rubber-band inside the list only: chaining drags the fixed shell under
    // the Safari toolbar, which shows the blurred toolbar region on top.
    overscroll-behavior: contain;
}

// Jump-to-latest pill, centered just above the floating composer: shows
// while the user has scrolled away from the bottom during a stream.
.jump-down {
    position: absolute;
    bottom: calc(var(--composer-h, 10rem) + 0.75rem);
    left: 50%;
    transform: translateX(-50%);
    z-index: 6;
    display: grid;
    place-items: center;
    width: 2.4rem;
    height: 2.4rem;
    border: 1px solid var(--border);
    border-radius: 50%;
    background: var(--bg);
    color: var(--muted);
    cursor: pointer;
    box-shadow: 0 2px 10px rgb(0 0 0 / 0.15);

    &:hover {
        color: var(--text);
    }
}

.jump-enter-active,
.jump-leave-active {
    transition:
        opacity 0.15s ease,
        transform 0.15s ease;
}

.jump-enter-from,
.jump-leave-to {
    opacity: 0;
    transform: translateX(-50%) translateY(0.4rem);
}

.thread-inner {
    max-width: 52rem;
    margin: 0 auto;
    padding: 1.6rem 1rem;
    // Reserve the overlaying composer's height so the last message can scroll clear of it
    padding-bottom: calc(var(--composer-h, 10rem) + 2.4rem);
}

.empty {
    color: var(--muted);
}

// The thread composer floats over the list: the list scrolls underneath it,
// a soft blur fades it out behind, and the solid background at the bottom
// keeps the disclaimer and picker readable.
.thread .composer-wrap {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    z-index: 5;
    max-width: 52rem;
    margin: 0 auto;
    padding: 0 1rem calc(0.5rem + min(env(safe-area-inset-bottom, 0px), 1rem));

    &::before {
        content: "";
        position: absolute;
        inset: 0;
        z-index: -1;
        background: linear-gradient(to bottom, transparent, var(--bg) 40%);
        backdrop-filter: blur(6px);
        -webkit-backdrop-filter: blur(6px);
        mask-image: linear-gradient(to bottom, transparent, black 40%);
        -webkit-mask-image: linear-gradient(to bottom, transparent, black 40%);
        pointer-events: none;
    }
}

:deep(.horizon-content) {
    max-width: 36rem;
    width: 100%;

    .composer-wrap {
        padding: 0;
    }
}

.under-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 1rem;
    margin-top: 0.3rem;

    // Narrow screens: picker row first, disclaimer underneath at full width
    @media all and (max-width: variables.$s) {
        flex-wrap: wrap;
        flex-direction: row-reverse;
        row-gap: 0.15rem;

        > :last-child {
            order: 1;
            margin-left: auto;
        }

        .disclaimer {
            order: 2;
        }
    }
}

.disclaimer {
    font-size: 0.75rem;
    color: var(--muted);
    margin: 0;
    min-width: 0;
    width: fit-content;
}

.reconnecting {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0 0 0.4rem;
}

// The compaction button sits above the composer, right-aligned; the note
// rows below it use the same bottom margin to keep the stack even.
.composer-actions {
    display: flex;
    justify-content: flex-end;
    margin: 0 0 0.4rem;
}

// Same note surface as the shared StatusNote: tinted panel with a ring and
// a leading icon, so the failure reads as a note, not a text color change.
.error {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
    margin: 0 0 0.4rem;
    padding: 0.45rem 0.6rem;
    color: var(--danger);
    font-size: 0.85rem;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    border-radius: 0.5rem;
    background: color-mix(in srgb, var(--danger) 10%, transparent);

    .icon {
        width: 1rem;
        height: 1rem;
        flex-shrink: 0;
        margin-top: 0.1rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .body {
        min-width: 0;
    }

    .error-detail {
        display: block;
        margin-top: 0.2rem;
        overflow-wrap: anywhere;
    }

    button {
        border: none;
        background: none;
        color: var(--hz-2);
        cursor: pointer;
        font: inherit;
        text-decoration: underline;
    }
}
</style>
