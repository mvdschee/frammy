<template>
    <figure v-if="isImage" class="file-card image">
        <img :src="fileUrl" :alt="name" loading="lazy" />
    </figure>
    <button v-else class="file-card" type="button" @click="download">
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
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
import { t } from "@/i18n";
import { downloadFile } from "../lib/attachments";

// One workspace file the model shared via the `share_file` tool call. The
// card renders from the call itself (path + conversation), so the model never
// handles the URL; images preview inline, anything else downloads on click.
const props = defineProps<{ conversationId: string; path: string }>();

const IMAGE_EXTENSION = /\.(jpe?g|png|gif|webp|bmp|tiff)$/i;

const name = computed(() => props.path.split("/").pop() ?? props.path);
const fileUrl = computed(
    () =>
        `/api/v1/conversations/${props.conversationId}/files/${props.path.split("/").map(encodeURIComponent).join("/")}`,
);
const isImage = computed(() => IMAGE_EXTENSION.test(name.value));

const hint = ref(t("chat.fileCardDownload"));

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
        display: block;
        padding: 0.4rem;
        max-width: 100%;

        img {
            display: block;
            max-width: 100%;
            max-height: 20rem;
            border-radius: 0.4rem;
        }
    }

    &:not(.image) {
        cursor: pointer;

        &:hover {
            border-color: var(--accent, #7ab8ff);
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

    svg {
        flex-shrink: 0;
        color: var(--accent, #7ab8ff);
    }
}
</style>
