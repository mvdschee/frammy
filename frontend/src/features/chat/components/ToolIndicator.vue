<template>
    <div v-if="running || calls.length > 0" class="tool-block">
        <button class="summary" type="button" @click="expanded = !expanded">
            <span v-if="running" class="pulse" />
            <span class="label">
                {{
                    running
                        ? t("chat.usingTool")
                        : t("chat.usedTools").replace("{n}", String(calls.length))
                }}
            </span>
            <span v-if="!running" class="chevron" :class="{ open: expanded }">▾</span>
        </button>

        <ul v-if="running || expanded" class="calls">
            <li v-for="(call, i) in calls" :key="call.id" class="call">
                <button class="row" type="button" @click="toggle(i)">
                    <span class="done-dot" />
                    <span class="name">{{ call.name }}</span>
                    <span class="chevron" :class="{ open: openRows.has(i) }">›</span>
                </button>
                <pre v-if="openRows.has(i)" class="args">{{ formatArgs(call) }}</pre>
            </li>
            <li v-if="running" class="call">
                <div class="row static">
                    <span class="active-dot" />
                    <span class="name">{{ t("chat.toolRunning") }}</span>
                </div>
            </li>
        </ul>
    </div>
</template>

<script lang="ts" setup>
import { ref, watch } from "vue";
import type { ToolCall } from "../api/chat";
import { t } from "@/i18n";

const props = defineProps<{ running: boolean; calls: ToolCall[] }>();

const expanded = ref(false);
const openRows = ref(new Set<number>());

// A new streaming run re-opens the block; settled state leaves it collapsed.
watch(
    () => props.running,
    (running) => {
        if (running) {
            expanded.value = true;
            openRows.value = new Set();
        }
    },
);

function toggle(i: number): void {
    const next = new Set(openRows.value);
    if (next.has(i)) next.delete(i);
    else next.add(i);
    openRows.value = next;
}

function formatArgs(call: ToolCall): string {
    try {
        return JSON.stringify(JSON.parse(call.arguments_json), null, 2);
    } catch {
        return call.arguments_json;
    }
}
</script>

<style lang="scss" scoped>
.tool-block {
    margin: 0.3rem 0;
    font-size: 0.85rem;
    color: var(--muted);
}

.summary {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    padding: 0;

    .chevron {
        font-size: 0.7rem;
        transition: transform 0.15s ease;

        &.open {
            transform: rotate(180deg);
        }
    }
}

.pulse,
.done-dot,
.active-dot {
    width: 0.45rem;
    height: 0.45rem;
    border-radius: 50%;
    flex: none;
}

.pulse {
    background: var(--accent);
    animation: pulse 1s ease-in-out infinite;
}

.active-dot {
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

.calls {
    list-style: none;
    margin: 0.35rem 0 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.7rem;
    overflow: hidden;
    max-width: 32rem;

    .call + .call {
        border-top: 1px solid var(--border);
    }
}

.row {
    display: flex;
    width: 100%;
    align-items: center;
    gap: 0.5rem;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    padding: 0.45rem 0.7rem;
    text-align: left;

    &.static {
        cursor: default;
    }

    .name {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .chevron {
        font-size: 0.9rem;
        opacity: 0.7;
        transition: transform 0.15s ease;

        &.open {
            transform: rotate(90deg);
        }
    }
}

.args {
    margin: 0;
    padding: 0.4rem 0.7rem 0.6rem 1.65rem;
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 0.72rem;
    color: var(--muted);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
}
</style>
