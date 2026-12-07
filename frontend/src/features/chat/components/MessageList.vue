<template>
    <ol class="messages">
        <MessageBubble v-for="m in messages" :key="m.id" :message="m" />
    </ol>
</template>

<script lang="ts" setup>
import type { Message } from "@/features/chat/api/chat";
import MessageBubble from "./MessageBubble.vue";

defineProps<{ messages: Message[] }>();
</script>

<style lang="scss" scoped>
.messages {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 1.2rem;
}
</style>
