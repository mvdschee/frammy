<template>
    <li class="bubble user">
        <div v-if="parsed.ref" class="design-ref" :title="parsed.ref.text || undefined">
            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                <path d="M5 3l14 7-6 2-2 6z" />
            </svg>
            <span class="file">
                {{ t("chat.selectedElement").replace("{name}", designRefFileLabel(parsed.ref.file)) }}
            </span>
        </div>
        <p v-if="parsed.content" class="content">{{ parsed.content }}</p>
        <div v-if="message.attachments.length" class="attachments">
            <template v-for="attachment in message.attachments" :key="attachment.id">
                <AttachmentImage v-if="isImageAttachment(attachment.media_type)" :id="attachment.id" />
                <AttachmentFile v-else :attachment="attachment" />
            </template>
        </div>
    </li>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import type { Message } from "@/features/chat/api/chat";
import { isImageAttachment } from "../lib/attachments";
import { designRefFileLabel, splitDesignRef } from "../lib/designRef";
import { t } from "@/i18n";
import AttachmentFile from "./AttachmentFile.vue";
import AttachmentImage from "./AttachmentImage.vue";

const props = defineProps<{ message: Message }>();
const parsed = computed(() => splitDesignRef(props.message.content));
</script>

<style lang="scss" scoped>
.bubble.user {
    margin-left: auto;
    max-width: 75%;
    padding: 0.6rem 0.9rem;
    border-radius: 1rem;
    background: var(--raised);
}

.design-ref {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    max-width: 100%;
    margin-bottom: 0.35rem;
    padding: 0.2rem 0.5rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    font-size: 0.78rem;

    .icon {
        flex-shrink: 0;
        width: 0.85rem;
        height: 0.85rem;
        fill: none;
        stroke: var(--muted);
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .file {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
}

.content {
    margin: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
}

.attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin-top: 0.4rem;
}
</style>
