<template>
    <li class="bubble" :class="role">
        <ReasoningBlock v-if="role !== 'user' && message.reasoning" :text="message.reasoning" :streaming="thinking" />
        <ToolIndicator
            :running="toolRunning ?? false"
            :running-name="runningToolName ?? null"
            :calls="indicatorCalls"
        />
        <p v-if="role === 'user' && message.content" class="content">{{ message.content }}</p>
        <!-- markdown is sanitized in renderMarkdown -->
        <!-- eslint-disable-next-line vue/no-v-html -->
        <div v-else-if="role !== 'user'" class="content prose" v-html="rendered" @click="onContentClick" />
        <div v-if="sharedFiles.length" class="shared-files">
            <FileCard v-for="file in sharedFiles" :key="file.id" :conversation-id="conversationId" :path="file.path" />
        </div>
        <div v-if="message.attachments.length" class="attachments">
            <AttachmentImage v-for="attachment in message.attachments" :key="attachment.id" :id="attachment.id" />
        </div>
        <span v-if="live && !toolRunning" class="working" role="status" :aria-label="t('chat.working')">
            <i />
            <i />
            <i />
        </span>
    </li>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import type { Message, ToolCall } from "@/features/chat/api/chat";
import { t } from "@/i18n";
import { renderMarkdown } from "../lib/markdown";
import AttachmentImage from "./AttachmentImage.vue";
import FileCard from "./FileCard.vue";
import ReasoningBlock from "./ReasoningBlock.vue";
import ToolIndicator from "./ToolIndicator.vue";

// A persisted message, or a round of the streaming reply (`live`, with a
// possibly running tool) rendered ahead of the history it is about to join.
const props = defineProps<{
    message: Message;
    conversationId: string;
    live?: boolean;
    thinking?: boolean;
    toolRunning?: boolean;
    runningToolName?: string | null;
}>();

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

// share_file cards render as first-class file cards, not tool rows.
const indicatorCalls = computed(() => toolCalls.value.filter((call) => call.name !== "share_file"));

const sharedFiles = computed(() =>
    toolCalls.value.flatMap((call) => {
        if (call.name !== "share_file") return [];
        try {
            const path = (JSON.parse(call.arguments_json) as { path?: string }).path;
            return path ? [{ id: call.id, path }] : [];
        } catch {
            return [];
        }
    }),
);

const checkIcon =
    `<svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none"` +
    ` stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">` +
    `<path d="M20 6 9 17l-5-5"/>` +
    `</svg>`;

function onContentClick(event: MouseEvent) {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>(".code-block-copy");
    if (!button || button.classList.contains("copied")) return;
    const code = button.closest(".code-block")?.querySelector("code")?.textContent ?? "";
    void navigator.clipboard.writeText(code).then(
        () => {
            const original = button.innerHTML;
            button.innerHTML = checkIcon;
            button.classList.add("copied");
            setTimeout(() => {
                button.innerHTML = original;
                button.classList.remove("copied");
            }, 1500);
        },
        () => {
            button.classList.add("failed");
            setTimeout(() => button.classList.remove("failed"), 1500);
        },
    );
}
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

.attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin-top: 0.4rem;
}

.shared-files {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    margin-top: 0.4rem;
}

// Signals that the reply is still streaming while nothing else on screen
// is moving (waiting for the first token or for a tool call to come in).
.working {
    display: inline-flex;
    gap: 0.3rem;
    margin-top: 0.4rem;

    i {
        width: 0.35rem;
        height: 0.35rem;
        border-radius: 50%;
        background: var(--accent);
        animation: working 1.2s ease-in-out infinite;

        &:nth-child(2) {
            animation-delay: 0.15s;
        }

        &:nth-child(3) {
            animation-delay: 0.3s;
        }
    }
}

@keyframes working {
    30% {
        opacity: 1;
        transform: translateY(-0.15rem);
    }

    0%,
    60%,
    100% {
        opacity: 0.25;
        transform: translateY(0);
    }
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
        font-size: 0.86em;
        background: var(--action, #383547);
        border: 1px solid var(--border, #383547);
        padding: 0.1em 0.4em;
        border-radius: 0.35rem;
        color: var(--text, #efeeea);
    }

    /* Editor-style fenced code block (VSCode Dark+) */
    :deep(.code-block) {
        margin: 0.6rem 0;
        border: 1px solid var(--border, #383547);
        border-radius: 0.6rem;
        background: #1e1e1e;
        overflow: hidden;

        &:last-child {
            margin-bottom: 0;
        }

        .code-block-top {
            display: flex;
            align-items: center;
            justify-content: space-between;
            gap: 0.75rem;
            padding: 0.45rem 0.75rem 0;
        }

        .code-block-lang {
            font-family: var(--font-mono, ui-monospace, monospace);
            font-size: 0.7rem;
            letter-spacing: 0.05em;
            text-transform: lowercase;
            color: #858585;
        }

        .code-block-copy {
            display: flex;
            color: #858585;
            background: none;
            border: none;
            padding: 0.15rem;
            border-radius: 0.25rem;
            cursor: pointer;

            svg {
                display: block;
            }

            &:hover {
                color: #cccccc;
                background: #2a2d2e;
            }

            &.copied {
                color: #6a9955;
                background: none;
            }

            &.failed {
                color: #d16969;
                background: none;
            }
        }

        pre {
            margin: 0;
            padding: 0.35rem 1rem 0.8rem;
            overflow-x: auto;
        }

        code.hljs {
            display: block;
            background: none;
            border: none;
            padding: 0;
            font-size: 0.82rem;
            line-height: 1.55;
            color: #d4d4d4;
        }

        /* VSCode Dark+ token colors */
        .hljs-comment,
        .hljs-quote {
            color: #6a9955;
            font-style: italic;
        }

        .hljs-keyword,
        .hljs-selector-tag,
        .hljs-literal,
        .hljs-selector-id,
        .hljs-tag,
        .hljs-name {
            color: #569cd6;
        }

        .hljs-string,
        .hljs-doctag,
        .hljs-regexp {
            color: #ce9178;
        }

        .hljs-regexp {
            color: #d16969;
        }

        .hljs-number,
        .hljs-addition {
            color: #b5cea8;
        }

        .hljs-title,
        .hljs-title.function_,
        .hljs-built_in,
        .hljs-section {
            color: #dcdcaa;
        }

        .hljs-title.class_,
        .hljs-type,
        .hljs-selector-class {
            color: #4ec9b0;
        }

        .hljs-attr,
        .hljs-attribute,
        .hljs-variable,
        .hljs-template-variable,
        .hljs-params,
        .hljs-property {
            color: #9cdcfe;
        }

        .hljs-constant,
        .hljs-symbol {
            color: #4fc1ff;
        }

        .hljs-meta,
        .hljs-bullet {
            color: #d7ba7d;
        }

        .hljs-deletion {
            color: #d16969;
        }

        .hljs-emphasis {
            font-style: italic;
        }

        .hljs-strong {
            font-weight: 600;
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
