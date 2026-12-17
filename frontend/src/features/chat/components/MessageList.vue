<template>
    <ol class="messages">
        <MessageBubble v-for="m in messages" :key="m.id" :message="m" :conversation-id="conversationId" />
        <!-- The streaming reply renders through the same bubbles as the history
             it becomes, so replacing it with persisted messages when the stream
             ends restyles and moves nothing. -->
        <MessageBubble
            v-for="(round, i) in live"
            :key="`live-${i}`"
            :message="asMessage(round, i)"
            :conversation-id="conversationId"
            :live="!round.done"
            :thinking="round.thinking"
            :tool-running="round.toolRunning"
            :running-tool-name="round.runningToolName"
        />
    </ol>
</template>

<script lang="ts" setup>
import type { Message } from "@/features/chat/api/chat";
import type { StreamRound } from "../composables/useChat";
import MessageBubble from "./MessageBubble.vue";

defineProps<{ messages: Message[]; conversationId: string; live?: StreamRound[] }>();

// A streaming round in the persisted message shape.
function asMessage(round: StreamRound, index: number): Message {
    return {
        id: `live-${index}`,
        conversation_id: "",
        role: "assistant",
        content: round.text,
        reasoning: round.reasoning,
        tool_call_id: null,
        tool_calls_json: round.toolCalls.length > 0 ? JSON.stringify(round.toolCalls) : null,
        created_at: "",
        attachments: [],
    };
}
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
