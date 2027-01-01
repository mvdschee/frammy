<template>
    <figure v-if="isImage" class="file-card image">
        <img :src="fileUrl" :alt="name" loading="lazy" />
        <button
            class="download"
            type="button"
            :aria-label="t('chat.download')"
            :title="t('chat.download')"
            @click="download"
        >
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
                <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
                <path d="M7 10l5 5 5-5" />
                <path d="M12 15V3" />
            </svg>
        </button>
    </figure>
    <button v-else-if="!isPreview" class="file-card" type="button" @click="download">
        <svg
            xmlns="http://www.w3.org/2000/svg"
            width="18"
            height="18"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
            <path d="M14 2v4a2 2 0 0 0 2 2h4" />
        </svg>
        <span class="name">{{ name }}</span>
        <span class="hint">{{ hint }}</span>
    </button>
    <div v-else class="file-card preview">
        <button class="preview-toggle" type="button" @click="openPreview">
            <svg
                xmlns="http://www.w3.org/2000/svg"
                width="18"
                height="18"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
                stroke-linejoin="round"
                aria-hidden="true"
            >
                <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                <path d="M14 2v4a2 2 0 0 0 2 2h4" />
            </svg>
            <span class="name">{{ name }}</span>
            <span class="hint">{{ t("chat.fileCardPreviewOpen") }}</span>
        </button>
        <button
            class="download"
            type="button"
            :aria-label="t('chat.download')"
            :title="t('chat.download')"
            @click="download"
        >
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
                <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
                <path d="M7 10l5 5 5-5" />
                <path d="M12 15V3" />
            </svg>
        </button>
    </div>
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
import { t } from "@/i18n";
import { downloadFile } from "../lib/attachments";
import { useFilePreview } from "../composables/useFilePreview";

// One workspace file the model shared via the `share_file` tool call. The
// card renders from the call itself (path + conversation), so the model never
// handles the URL; images preview inline, HTML/SVG files open the studio side
// panel preview, anything else downloads on click.
const props = defineProps<{ conversationId: string; path: string }>();

const { open: openFilePreview } = useFilePreview();

const IMAGE_EXTENSION = /\.(jpe?g|png|gif|webp|bmp|tiff)$/i;
const PREVIEW_EXTENSION = /\.(html?|svg)$/i;

const name = computed(() => props.path.split("/").pop() ?? props.path);
const fileUrl = computed(
    () =>
        `/api/v1/conversations/${props.conversationId}/files/${props.path.split("/").map(encodeURIComponent).join("/")}`,
);
const isImage = computed(() => IMAGE_EXTENSION.test(name.value));
const isPreview = computed(() => PREVIEW_EXTENSION.test(name.value));

const hint = ref(t("chat.fileCardPreviewOpen"));

function openPreview(): void {
    openFilePreview({ conversationId: props.conversationId, path: props.path });
}

async function download(): Promise<void> {
    hint.value = t("chat.fileCardLoading");
    try {
        await downloadFile(fileUrl.value, name.value);
        hint.value = t("chat.fileCardDownload");
    } catch {
        hint.value = t("chat.fileCardError");
        setTimeout(() => {
            hint.value = t("chat.fileCardDownload");
        }, 2500);
    }
}
</script>

<style lang="scss" scoped>
.file-card {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0.4rem 0 0;
    padding: 0.6rem 0.8rem;
    border: 1px solid var(--border, #383547);
    border-radius: 0.6rem;
    background: var(--raised, #2a2734);
    max-width: 24rem;
    color: var(--text, #efeeea);
    font: inherit;
    text-align: left;

    &.image {
        position: relative;
        display: block;
        padding: 0.4rem;
        max-width: 100%;

        img {
            display: block;
            max-width: 100%;
            max-height: 20rem;
            border-radius: 0.4rem;
        }

        .download {
            position: absolute;
            top: 0.7rem;
            right: 0.7rem;
            background: rgba(0, 0, 0, 0.55);
            color: #efeeea;

            &:hover {
                background: rgba(0, 0, 0, 0.8);
                color: #efeeea;
            }
        }
    }

    &:not(.image) {
        cursor: pointer;

        &:hover {
            border-color: var(--accent, #7ab8ff);
        }
    }

    .download {
        display: grid;
        place-items: center;
        flex-shrink: 0;
        width: 2rem;
        height: 2rem;
        border: none;
        border-radius: 0.4rem;
        background: none;
        color: var(--muted, rgba(255, 255, 255, 0.65));
        cursor: pointer;

        &:hover {
            background: var(--hover, rgba(255, 255, 255, 0.08));
            color: var(--text, #efeeea);
        }
    }

    &.preview {
        max-width: 24rem;
        padding: 0.2rem;
        gap: 0.2rem;

        .preview-toggle {
            display: flex;
            align-items: center;
            gap: 0.6rem;
            flex: 1;
            min-width: 0;
            padding: 0.4rem 0.4rem;
            border: none;
            border-radius: 0.4rem;
            background: none;
            color: inherit;
            font: inherit;
            text-align: left;
            cursor: pointer;

            &:hover {
                background: var(--hover, rgba(255, 255, 255, 0.08));
            }

            svg {
                flex-shrink: 0;
                color: var(--accent, #7ab8ff);
            }
        }
    }

    .name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 0.9rem;
    }

    .hint {
        margin-left: auto;
        flex-shrink: 0;
        font-size: 0.72rem;
        color: var(--muted, rgba(255, 255, 255, 0.65));
    }
}
</style>
