<template>
    <form class="composer" @submit.prevent="submit">
        <ul v-if="pendingAttachments.length" class="attachments">
            <li v-for="(pending, index) in pendingAttachments" :key="pending.url">
                <img :src="pending.url" alt="" />
                <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="removePending(index)">
                    ✕
                </button>
            </li>
        </ul>
        <ul v-if="pendingArtifact || pendingGroup || pendingProject" class="artifact-draft">
            <li v-if="pendingArtifact">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <rect x="3" y="3" width="18" height="18" rx="3" />
                    <path d="M3 9h18M9 21V9" />
                </svg>
                <span class="name">{{ pendingArtifact.title }}</span>
                <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="clearArtifact">
                    ✕
                </button>
            </li>
            <li v-if="pendingGroup">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
                </svg>
                <span class="name">{{ pendingGroup.name }}</span>
                <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="pendingGroup = null">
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
                        <button type="button" class="menu-item" role="menuitem" @click="onAttachImage">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <rect x="3" y="4" width="18" height="16" rx="3" />
                                <circle cx="8.5" cy="9.5" r="1.5" />
                                <path d="m4 17 5-5 4 4 3-3 4 4" />
                            </svg>
                            <span class="menu-label">{{ t("chat.attachImage") }}</span>
                        </button>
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
                                <p v-if="artifactsLoading" class="menu-note">{{ t("page.loading") }}</p>
                                <p v-else-if="artifactsFailed" class="menu-note">{{ t("artifacts.loadFailed") }}</p>
                                <p v-else-if="artifacts.length === 0" class="menu-note">{{ t("artifacts.empty") }}</p>
                                <template v-else>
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
                    </div>
                </div>
                <input ref="picker" type="file" accept="image/*" multiple hidden @change="onPicked" />
            </div>
            <div class="slot">
                <slot name="right" />
                <!-- While a reply streams, the send button becomes stop: it
                     halts generation server-side; partial output persists. -->
                <button v-if="busy" type="button" class="send stop" :aria-label="t('chat.stop')" @click="onStop">
                    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                        <rect x="6" y="6" width="12" height="12" rx="2" fill="currentColor" />
                    </svg>
                </button>
                <button
                    v-else-if="draft.trim() !== '' || pendingAttachments.length"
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
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { useChat } from "@/features/chat/composables/useChat";
import { listArtifacts, type ArtifactListItem } from "@/features/artifacts/api/artifacts";

// `locked` blocks the composer without the busy state's stop button: the
// conversation is hard-capped and must be compacted before the next send.
// `allowArtifact` adds the design picker to the "+" menu (hero composer only):
// an existing chat keeps the artifact it started with.
const props = defineProps<{ busy: boolean; locked?: boolean; allowArtifact?: boolean }>();
const emit = defineEmits<{ send: [content: string] }>();

const {
    pendingAttachments,
    pendingArtifact,
    pendingGroup,
    pendingProject,
    attachmentError,
    attach,
    removePending,
    stop,
} = useChat();

const menuOpen = ref(false);
const showArtifacts = ref(false);
const addWrap = ref<HTMLElement | null>(null);
const artifacts = ref<ArtifactListItem[]>([]);
const artifactsLoading = ref(false);
const artifactsFailed = ref(false);

async function loadArtifacts(): Promise<void> {
    artifactsLoading.value = true;
    artifactsFailed.value = false;
    try {
        artifacts.value = await listArtifacts();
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
        return;
    }
    if (props.allowArtifact) void loadArtifacts();
}

function closeMenu(): void {
    menuOpen.value = false;
    showArtifacts.value = false;
}

function onAttachImage(): void {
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

function clearArtifact(): void {
    pendingArtifact.value = null;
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

function onPicked(): void {
    const files = Array.from(picker.value?.files ?? []);
    if (files.length) attach(files);
    if (picker.value) picker.value.value = "";
}

function submit(): void {
    const content = draft.value.trim();
    // An image-only message is valid: text may be empty while files wait.
    if ((!content && !pendingAttachments.value.length) || props.busy || props.locked) return;
    emit("send", content);
    draft.value = "";
}
</script>

<style lang="scss" scoped>
.composer {
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 1.25rem;
    padding: 0.9rem 1rem 0.55rem;

    &:focus-within {
        border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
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
            width: 4rem;
            height: 4rem;
        }

        img {
            width: 100%;
            height: 100%;
            object-fit: cover;
            border-radius: 0.6rem;
            display: block;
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
