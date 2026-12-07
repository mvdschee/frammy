<template>
    <li class="bubble" :class="role">
        <ToolIndicator :running="false" :calls="toolCalls" />
        <p v-if="role === 'user'" class="content">{{ message.content }}</p>
        <!-- markdown is sanitized in renderMarkdown -->
        <!-- eslint-disable-next-line vue/no-v-html -->
        <div v-else class="content prose" v-html="rendered" />
    </li>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import type { Message, ToolCall } from "@/features/chat/api/chat";
import { renderMarkdown } from "../lib/markdown";
import ToolIndicator from "./ToolIndicator.vue";

const props = defineProps<{ message: Message }>();

const role = computed(() => (props.message.role === "user" ? "user" : "assistant"));
const rendered = computed(() => renderMarkdown(props.message.content));

const toolCalls = computed<ToolCall[]>(() => {
    if (!props.message.tool_calls_json) return [];
    try {
        return JSON.parse(props.message.tool_calls_json) as ToolCall[];
    } catch {
        return [];
    }
});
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
    overflow-wrap: anywhere;
}

.user .content {
    white-space: pre-wrap;
}

/* Assistant markdown prose */
.prose {
    line-height: 1.55;

    :deep(p) {
        margin: 0 0 0.75rem;

        &:last-child {
            margin-bottom: 0;
        }
    }

    :deep(h1),
    :deep(h2),
    :deep(h3),
    :deep(h4),
    :deep(h5),
    :deep(h6) {
        margin: 1.25rem 0 0.5rem;
        line-height: 1.3;

        &:first-child {
            margin-top: 0;
        }
    }

    :deep(h1) {
        font-size: 1.3rem;
    }

    :deep(h2) {
        font-size: 1.18rem;
    }

    :deep(h3) {
        font-size: 1.08rem;
    }

    :deep(h4),
    :deep(h5),
    :deep(h6) {
        font-size: 1rem;
    }

    :deep(ul),
    :deep(ol) {
        margin: 0.5rem 0;
        padding-left: 1.4rem;

        &:last-child {
            margin-bottom: 0;
        }
    }

    :deep(li > ul),
    :deep(li > ol) {
        margin: 0.25rem 0;
    }

    :deep(blockquote) {
        margin: 0.5rem 0;
        padding: 0.25rem 0.9rem;
        border-left: 3px solid var(--border, rgba(255, 255, 255, 0.14));
        color: var(--muted, rgba(255, 255, 255, 0.65));

        > blockquote {
            margin: 0.25rem 0;
        }
    }

    :deep(hr) {
        border: none;
        border-top: 1px solid var(--border, rgba(255, 255, 255, 0.14));
        margin: 1rem 0;
    }

    :deep(a) {
        color: var(--accent, #7ab8ff);
    }

    :deep(img) {
        max-width: 100%;
        border-radius: 0.5rem;
    }

    :deep(code) {
        font-family: var(--font-mono, ui-monospace, monospace);
        font-size: 0.9em;
        background: var(--raised);
        padding: 0.1rem 0.35rem;
        border-radius: 0.3rem;
    }

    :deep(pre) {
        background: var(--raised);
        padding: 0.8rem 1rem;
        border-radius: 0.6rem;
        overflow-x: auto;
        margin: 0.6rem 0;

        &:last-child {
            margin-bottom: 0;
        }

        code {
            padding: 0;
            background: none;
        }
    }

    :deep(table) {
        border-collapse: collapse;
        margin: 0.6rem 0;

        &:last-child {
            margin-bottom: 0;
        }
    }

    :deep(th),
    :deep(td) {
        border: 1px solid var(--border, rgba(255, 255, 255, 0.14));
        padding: 0.3rem 0.65rem;
        text-align: left;
    }

    :deep(input[type="checkbox"]) {
        margin-right: 0.4rem;
    }
}
</style>
