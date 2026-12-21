<template>
    <ol class="messages">
        <template v-for="item in items" :key="item.key">
            <MessageBubble v-if="item.kind === 'user'" :message="item.message" />
            <AssistantTurn
                v-else-if="item.kind === 'turn'"
                :messages="item.messages"
                :conversation-id="conversationId"
            />
            <!-- Marks the boundary the latest summary covers: below it the
                 history is verbatim, above it only the summary goes out. -->
            <li v-else class="compacted" role="status">
                {{ notice }}
            </li>
        </template>
        <!-- The streaming reply renders through the same turn as the history
             it becomes, so replacing it with persisted messages when the
             stream ends restyles and moves nothing. -->
        <AssistantTurn
            v-if="live && live.length > 0"
            key="live"
            :rounds="live"
            :conversation-id="conversationId"
            live
        />
    </ol>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import { t } from "@/i18n";
import { formatTokenCount } from "@/shared/utils";
import type { CompactionRow, Message } from "@/features/chat/api/chat";
import type { StreamRound } from "../composables/useChat";
import AssistantTurn from "./AssistantTurn.vue";
import MessageBubble from "./MessageBubble.vue";

const props = defineProps<{
    messages: Message[];
    conversationId: string;
    live?: StreamRound[];
    compaction?: CompactionRow | null;
}>();

type ListItem =
    | { kind: "user"; key: string; message: Message }
    | { kind: "turn"; key: string; messages: Message[] }
    | { kind: "notice"; key: string };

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

// Consecutive assistant rounds between two user messages are one turn: the
// intermediate reasoning, tool calls and commentary fold into its trace.
const items = computed<ListItem[]>(() => {
    const out: ListItem[] = [];
    let turn: Message[] = [];
    const flushTurn = (): void => {
        if (turn.length === 0) return;
        out.push({ kind: "turn", key: `turn-${turn[0].id}`, messages: turn });
        turn = [];
    };

    props.messages.forEach((message, index) => {
        if (message.role === "user") {
            flushTurn();
            out.push({ kind: "user", key: message.id, message });
        } else {
            turn.push(message);
        }
        if (index === noticeAfter.value) {
            flushTurn();
            out.push({ kind: "notice", key: `notice-${index}` });
        }
    });
    flushTurn();
    return out;
});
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
