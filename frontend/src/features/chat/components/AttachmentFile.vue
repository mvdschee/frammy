<template>
    <button type="button" class="attachment-file" :title="t('chat.download')" @click="download">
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
        <span class="meta">
            <span class="name">{{ name }}</span>
            <span class="size">{{ formatBytes(attachment.size) }}</span>
        </span>
    </button>
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
import { t } from "@/i18n";
import { formatBytes } from "@/shared/utils";
import { toastError } from "@/shared/composables/useToast";
import type { MessageAttachment } from "@/features/chat/api/chat";
import { downloadAttachment } from "../lib/attachments";

const props = defineProps<{ attachment: MessageAttachment }>();

const name = computed(() => props.attachment.file_name ?? `attachment-${props.attachment.id.slice(0, 8)}`);
const busy = ref(false);

async function download(): Promise<void> {
    if (busy.value) return;
    busy.value = true;
    try {
        await downloadAttachment(props.attachment.id, name.value);
    } catch {
        toastError("chat.fileCardError");
    } finally {
        busy.value = false;
    }
}
</script>

<style lang="scss" scoped>
.attachment-file {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    max-width: 18rem;
    padding: 0.55rem 0.75rem;
    border: 1px solid var(--border);
    border-radius: 0.6rem;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;

    &:hover {
        border-color: var(--accent);
    }

    svg {
        flex-shrink: 0;
        color: var(--accent);
    }

    .meta {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }

    .name {
        font-size: 0.85rem;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .size {
        font-size: 0.72rem;
        color: var(--muted);
    }
}
</style>
