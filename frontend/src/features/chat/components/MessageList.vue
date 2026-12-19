<template>
    <ol class="messages">
        <template v-for="(m, i) in messages" :key="m.id">
            <MessageBubble :message="m" :conversation-id="conversationId" />
            <!-- Marks the boundary the latest summary covers: below it the
                 history is verbatim, above it only the summary goes out. -->
            <li v-if="noticeAfter === i" class="compacted" role="status">
                {{ notice }}
            </li>
        </template>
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
import { computed } from "vue";
import { t } from "@/i18n";
import { formatTokenCount } from "@/shared/utils";
import type { CompactionRow, Message } from "@/features/chat/api/chat";
import type { StreamRound } from "../composables/useChat";
import MessageBubble from "./MessageBubble.vue";

const props = defineProps<{
    messages: Message[];
    conversationId: string;
    live?: StreamRound[];
    compaction?: CompactionRow | null;
}>();

// The message index the notice renders after: the row's boundary message,
// when it is in the list. Rows without a resolvable boundary (pre-0017 rows,
// or a message past the fetched history) get no notice.
const noticeAfter = computed(() => {
    const covered = props.compaction?.covered_through;
    if (!covered) return -1;
    return props.messages.findIndex((m) => m.id === covered);
});

const notice = computed(() =>
    props.compaction
        ? t("chat.compactedNotice")
              .replace("{before}", formatTokenCount(props.compaction.tokens_before))
              .replace("{after}", formatTokenCount(props.compaction.tokens_after))
        : "",
);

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

    .compacted {
        align-self: center;
        margin: 0;
        font-size: 0.8rem;
        color: var(--muted);
    }
}
</style>
