<template>
    <div v-if="text" class="reasoning">
        <button class="toggle" :aria-expanded="open" @click="toggle">
            <svg class="chevron" :class="{ open }" viewBox="0 0 24 24" aria-hidden="true">
                <path d="m9 6 6 6-6 6" />
            </svg>
            <span>{{ t("chat.thinking") }}</span>
        </button>
        <p v-if="open" class="reasoning-text">{{ text }}</p>
        <p v-else-if="streaming" class="reasoning-text preview">{{ text }}</p>
    </div>
</template>

<script lang="ts" setup>
import { ref, watch } from "vue";
import { t } from "@/i18n";

const props = defineProps<{ text: string; streaming?: boolean }>();

// Open while the reasoning streams so all of it is readable; collapse again
// once thinking finishes, unless the user chose to keep it open.
const open = ref(!!props.streaming);
const pinned = ref(false);

function toggle(): void {
    open.value = !open.value;
    pinned.value = open.value;
}

watch(
    () => props.streaming,
    (streaming) => {
        if (streaming) open.value = true;
        else if (!pinned.value) open.value = false;
    },
);
</script>

<style lang="scss" scoped>
.reasoning {
    margin: 0 0 0.4rem;
    font-size: 0.85rem;
}

.toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0;
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;

    &:hover {
        color: var(--text);
    }

    .chevron {
        width: 0.85rem;
        height: 0.85rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
        transition: transform 0.15s;

        &.open {
            transform: rotate(90deg);
        }
    }
}

.reasoning-text {
    margin: 0.3rem 0 0;
    color: var(--muted);
    white-space: pre-wrap;
    line-height: 1.5;

    // Only while thinking streams: a three-line preview when collapsed.
    &.preview {
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 3;
        overflow: hidden;
    }
}
</style>
