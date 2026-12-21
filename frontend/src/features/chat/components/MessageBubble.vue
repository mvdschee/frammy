<template>
    <li class="bubble user">
        <p v-if="message.content" class="content">{{ message.content }}</p>
        <div v-if="message.attachments.length" class="attachments">
            <AttachmentImage v-for="attachment in message.attachments" :key="attachment.id" :id="attachment.id" />
        </div>
    </li>
</template>

<script lang="ts" setup>
import type { Message } from "@/features/chat/api/chat";
import AttachmentImage from "./AttachmentImage.vue";

defineProps<{ message: Message }>();
</script>

<style lang="scss" scoped>
.bubble.user {
    margin-left: auto;
    max-width: 75%;
    padding: 0.6rem 0.9rem;
    border-radius: 1rem;
    background: var(--raised);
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
