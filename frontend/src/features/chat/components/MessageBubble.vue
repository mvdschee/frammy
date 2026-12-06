<template>
    <li class="bubble" :class="role">
        <ToolIndicator :running="false" :calls-json="message.tool_calls_json" />
        <p class="content">{{ message.content }}</p>
    </li>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import type { Message } from "../api/chat";
import ToolIndicator from "./ToolIndicator.vue";

const props = defineProps<{ message: Message }>();

const role = computed(() => (props.message.role === "user" ? "user" : "assistant"));
</script>

<style lang="scss" scoped>
.bubble {
    &.user {
        margin-left: auto;
        max-width: 75%;
        padding: 0.6rem 0.9rem;
        border-radius: 1rem;
        background: var(--raised);
    }

    &.assistant {
        margin-right: auto;
        max-width: 100%;
    }
}

.content {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
}
</style>
