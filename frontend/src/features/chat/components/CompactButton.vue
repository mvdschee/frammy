<template>
    <Tooltip :label="tooltip">
        <button class="compact" :disabled="disabled" @click="$emit('compact')">
            <svg class="donut" viewBox="0 0 20 20" aria-hidden="true">
                <circle class="track" cx="10" cy="10" r="8" />
                <circle
                    class="arc"
                    cx="10"
                    cy="10"
                    r="8"
                    :stroke-dasharray="CIRCUMFERENCE"
                    :stroke-dashoffset="CIRCUMFERENCE * (1 - pct / 100)"
                />
            </svg>
            {{ t("chat.compactNow") }}
        </button>
    </Tooltip>
</template>

<script setup lang="ts">
import { computed } from "vue";
import Tooltip from "@/shared/components/Tooltip.vue";
import { formatTokenCount } from "@/shared/utils";
import type { CompactionStatus } from "@/features/chat/api/chat";
import { t } from "@/i18n";

const props = defineProps<{ status: CompactionStatus; disabled: boolean }>();
defineEmits<{ compact: [] }>();

const CIRCUMFERENCE = 2 * Math.PI * 8;

// The arc is the share of the model's full context window the next send
// would carry; only meaningful with a window (the button only shows when
// one exists).
const pct = computed(() => {
    if (!props.status.context_window) return 0;
    return Math.min(100, Math.round((props.status.estimated_tokens / props.status.context_window) * 100));
});

// "3K of 8K context used — 37% near the max."
const tooltip = computed(() =>
    t("chat.contextTooltip")
        .replace("{used}", formatTokenCount(props.status.estimated_tokens))
        .replace("{total}", formatTokenCount(props.status.context_window ?? 0))
        .replace("{p}", String(pct.value)),
);
</script>

<style lang="scss" scoped>
.compact {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.35rem 0.8rem;
    font: inherit;
    font-size: 0.8rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--muted);
    cursor: pointer;

    &:hover:not(:disabled) {
        color: var(--text);
    }

    &:disabled {
        opacity: 0.5;
        cursor: default;
    }

    .donut {
        width: 1.15rem;
        height: 1.15rem;

        .track,
        .arc {
            fill: none;
            stroke-width: 2.5;
        }

        .track {
            stroke: var(--border);
        }

        .arc {
            stroke: var(--accent);
            transform: rotate(-90deg);
            transform-origin: center;
            transition: stroke-dashoffset 0.3s ease;
        }
    }
}
</style>
