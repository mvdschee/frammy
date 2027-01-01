<template>
    <li class="turn">
        <div v-if="showTrace" class="trace">
            <button class="trace-summary" type="button" :aria-expanded="open" @click="open = !open">
                <span v-if="pulsing" class="pulse" />
                <span class="summary-text">{{ summary }}</span>
                <span class="chevron" :class="{ open }">›</span>
            </button>

            <ol v-if="open" class="trace-steps">
                <li v-for="step in model.trace" :key="step.id" class="step">
                    <template v-if="step.kind === 'thinking'">
                        <button
                            class="step-row"
                            type="button"
                            :aria-expanded="openThoughts.has(step.id)"
                            @click="toggleThought(step.id)"
                        >
                            <span class="step-kind">{{ t("chat.trace.thought") }}</span>
                            <span class="step-preview">{{ thoughtPreview(step.text) }}</span>
                            <span class="chevron" :class="{ open: openThoughts.has(step.id) }">›</span>
                        </button>
                        <p v-if="openThoughts.has(step.id)" class="thought-body">{{ step.text }}</p>
                    </template>

                    <!-- markdown is sanitized in renderMarkdown -->
                    <!-- eslint-disable-next-line vue/no-v-html -->
                    <div
                        v-else-if="step.kind === 'commentary'"
                        class="prose trace-text"
                        v-html="renderMarkdown(step.text)"
                        @click="onContentClick"
                    />

                    <template v-else>
                        <button
                            class="step-row"
                            type="button"
                            :aria-expanded="openTools.has(step.id)"
                            @click="toggleTool(step.id)"
                        >
                            <span v-if="step.running" class="pulse" />
                            <span v-else class="done-dot" />
                            <span class="tool-name">{{ step.call.name }}</span>
                            <span v-if="argPreview(step.call)" class="step-preview">{{ argPreview(step.call) }}</span>
                            <span class="chevron" :class="{ open: openTools.has(step.id) }">›</span>
                        </button>
                        <!-- markdown is sanitized in renderMarkdown -->
                        <!-- eslint-disable-next-line vue/no-v-html -->
                        <div
                            v-if="openTools.has(step.id)"
                            class="prose args"
                            v-html="renderToolArgs(step.call)"
                            @click="onContentClick"
                        />
                    </template>
                </li>
            </ol>
        </div>

        <!-- markdown is sanitized in renderMarkdown -->
        <!-- eslint-disable-next-line vue/no-v-html -->
        <div v-if="model.output" class="content prose" v-html="renderedOutput" @click="onContentClick" />

        <div v-if="model.sharedFiles.length" class="shared-files">
            <FileCard
                v-for="file in model.sharedFiles"
                :key="file.id"
                :conversation-id="conversationId"
                :path="file.path"
            />
        </div>

        <span v-if="live && !toolRunning && !thinking" class="working" role="status" :aria-label="t('chat.working')">
            <i />
            <i />
            <i />
        </span>
    </li>
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
import type { Message, ToolCall } from "@/features/chat/api/chat";
import type { StreamRound } from "@/features/chat/composables/useChat";
import { t } from "@/i18n";
import { renderCodeBlock, renderMarkdown } from "../lib/markdown";
import { prettyJson, turnFromMessages, turnFromRounds } from "../lib/turn";
import type { TurnModel } from "../lib/turn";
import FileCard from "./FileCard.vue";

const props = defineProps<{
    conversationId: string;
    messages?: Message[];
    rounds?: StreamRound[];
    live?: boolean;
}>();

// Both shapes fold into the same turn: reasoning and tool calls go into the
// trace, only the last round's text (when it is not a tool round) is output.
const model = computed<TurnModel>(() =>
    props.live ? turnFromRounds(props.rounds ?? [], true) : turnFromMessages(props.messages ?? []),
);

const lastRound = computed<StreamRound | null>(() =>
    props.live ? (props.rounds?.[props.rounds.length - 1] ?? null) : null,
);
const thinking = computed(() => !!lastRound.value?.thinking);
const toolRunning = computed(() => props.live && !!lastRound.value?.toolRunning);
const runningToolName = computed(() => lastRound.value?.runningToolName ?? null);

const showTrace = computed(() => model.value.trace.length > 0 || thinking.value || toolRunning.value);
const pulsing = computed(() => props.live && (thinking.value || toolRunning.value || model.value.trace.length === 0));

const summary = computed(() => {
    if (props.live && toolRunning.value) {
        return runningToolName.value
            ? t("chat.runningTool").replace("{name}", runningToolName.value)
            : t("chat.usingTool");
    }
    if (props.live && thinking.value) return t("chat.thinking");
    if (props.live && model.value.trace.length === 0 && model.value.sharedFiles.length === 0) {
        return t("chat.working");
    }
    return summaryParts(model.value) || t("chat.trace.activity");
});

const open = ref(false);
const openThoughts = ref(new Set<string>());
const openTools = ref(new Set<string>());

function flip(current: Set<string>, id: string): Set<string> {
    const next = new Set(current);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    return next;
}

function toggleThought(id: string): void {
    openThoughts.value = flip(openThoughts.value, id);
}

function toggleTool(id: string): void {
    openTools.value = flip(openTools.value, id);
}

// Tool names map to a short phrase; counted tools get singular/plural keys.
const TOOL_PHRASES: Record<string, string | [string, string]> = {
    read_file: ["chat.trace.readFile", "chat.trace.readFiles"],
    write_file: ["chat.trace.writeFile", "chat.trace.writeFiles"],
    list_files: "chat.trace.listFiles",
    web_search: "chat.trace.webSearch",
    web_fetch: ["chat.trace.webFetch", "chat.trace.webFetchMany"],
    get_current_time: "chat.trace.time",
    view_image: ["chat.trace.viewImage", "chat.trace.viewImages"],
    read_memory: "chat.trace.readMemory",
    save_memory: "chat.trace.saveMemory",
    delete_memory: "chat.trace.deleteMemory",
};

function toolPhrase(name: string, count: number): string {
    const entry = TOOL_PHRASES[name];
    if (!entry) return t("chat.trace.usedTool").replace("{name}", name);
    if (typeof entry === "string") return t(entry);
    return t(count === 1 ? entry[0] : entry[1]).replace("{n}", String(count));
}

function summaryParts(turn: TurnModel): string {
    const parts: string[] = [];
    if (turn.trace.some((step) => step.kind === "thinking")) parts.push(t("chat.trace.thought"));
    const counts = new Map<string, number>();
    for (const step of turn.trace) {
        if (step.kind !== "tool") continue;
        counts.set(step.call.name, (counts.get(step.call.name) ?? 0) + 1);
    }
    for (const [name, count] of counts) parts.push(toolPhrase(name, count));
    if (turn.sharedFiles.length > 0) {
        const key = turn.sharedFiles.length === 1 ? "chat.trace.sharedFile" : "chat.trace.sharedFiles";
        parts.push(t(key).replace("{n}", String(turn.sharedFiles.length)));
    }
    return parts.join(", ");
}

const renderedOutput = computed(() => renderMarkdown(model.value.output));

function thoughtPreview(text: string): string {
    return (text.split("\n").find((line) => line.trim().length > 0) ?? "").trim();
}

function argPreview(call: ToolCall): string {
    try {
        const args = JSON.parse(call.arguments_json) as Record<string, unknown>;
        for (const key of ["path", "query", "url", "name"]) {
            const value = args[key];
            if (typeof value === "string" && value.trim()) return value;
        }
    } catch {
        // malformed arguments still expand as raw text
    }
    return "";
}

function renderToolArgs(call: ToolCall): string {
    try {
        return renderCodeBlock(prettyJson(JSON.parse(call.arguments_json)), "json");
    } catch {
        return renderCodeBlock(call.arguments_json, "");
    }
}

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
.turn {
    margin-right: auto;
    max-width: 100%;
}

.trace {
    margin: 0 0 0.5rem;
    font-size: 0.85rem;
    color: var(--muted);
}

.trace-summary {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    max-width: 100%;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;

    &:hover {
        color: var(--text);
    }

    .summary-text {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .chevron {
        flex: none;
        font-size: 0.9rem;
        opacity: 0.7;
        transition: transform 0.15s ease;

        &.open {
            transform: rotate(90deg);
        }
    }
}

.pulse,
.done-dot {
    width: 0.45rem;
    height: 0.45rem;
    border-radius: 50%;
    flex: none;
}

.pulse {
    background: var(--accent);
    animation: pulse 1s ease-in-out infinite;
}

.done-dot {
    background: var(--muted);
    opacity: 0.6;
}

@keyframes pulse {
    50% {
        opacity: 0.3;
    }
}

.trace-steps {
    list-style: none;
    margin: 0.4rem 0 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.7rem;
    overflow: hidden;

    .step + .step {
        border-top: 1px solid var(--border);
    }
}

.step-row {
    display: flex;
    width: 100%;
    align-items: center;
    gap: 0.5rem;
    padding: 0.45rem 0.7rem;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }

    .step-preview {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--muted);
    }

    .chevron {
        flex: none;
        font-size: 0.9rem;
        opacity: 0.7;
        transition: transform 0.15s ease;

        &.open {
            transform: rotate(90deg);
        }
    }
}

.step-kind {
    flex: none;
    font-size: 0.78rem;
    color: var(--muted);
    opacity: 0.85;
}

.tool-name {
    flex: none;
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 0.78rem;
    color: var(--text);
}

.thought-body {
    margin: 0;
    padding: 0.1rem 0.7rem 0.6rem;
    color: var(--muted);
    font-size: 0.8rem;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
}

.args {
    padding: 0.55rem 0.7rem 0.7rem;

    :deep(.code-block) {
        margin: 0;
    }
}

.args.prose {
    :deep(.code-block pre) {
        overflow-x: visible;
    }

    :deep(.code-block code.hljs) {
        white-space: pre-wrap;
        overflow-wrap: anywhere;
    }
}

.trace-text {
    padding: 0.5rem 0.7rem;
    font-size: 0.82rem;
    line-height: 1.5;
    color: var(--muted);
}

.content {
    margin: 0;
    overflow-wrap: anywhere;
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

    // Tables never squeeze to fit: the wrapper scrolls sideways and the table
    // keeps a readable minimum width.
    :deep(.table-scroll) {
        margin: 0.6rem 0;
        overflow-x: auto;

        &:last-child {
            margin-bottom: 0;
        }
    }

    :deep(table) {
        border-collapse: collapse;
        min-width: 32rem;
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
