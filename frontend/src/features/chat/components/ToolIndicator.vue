<template>
    <div v-if="running" class="tool-indicator"><span class="pulse" /> {{ t("chat.usingTool") }}</div>
    <div v-else-if="names.length > 0" class="tool-chips">
        <span class="chip" v-for="name in names" :key="name">{{ name }}</span>
    </div>
</template>

<script lang="ts" setup>
import { computed } from "vue";
import type { ToolCall } from "../api/chat";
import { t } from "@/i18n";

const props = defineProps<{ running: boolean; callsJson: string | null }>();

const names = computed<string[]>(() => {
    if (!props.callsJson) return [];
    try {
        return (JSON.parse(props.callsJson) as ToolCall[]).map((c) => c.name);
    } catch {
        return [];
    }
});
</script>

<style lang="scss" scoped>
.tool-indicator {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.85rem;
    color: var(--muted);
}

.pulse {
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse 1s ease-in-out infinite;
}

@keyframes pulse {
    50% {
        opacity: 0.3;
    }
}

.tool-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
    margin: 0.2rem 0;
}

.chip {
    font-size: 0.75rem;
    padding: 0.1rem 0.5rem;
    border-radius: 999px;
    background: var(--raised);
    border: 1px solid var(--border);
    color: var(--muted);
}
</style>
