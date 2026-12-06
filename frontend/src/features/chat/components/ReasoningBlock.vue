<template>
    <details v-if="text" class="reasoning">
        <summary>{{ t("chat.thinking") }}</summary>
        <p class="reasoning-text">{{ text }}</p>
    </details>
</template>

<script lang="ts" setup>
import { t } from "@/i18n";

defineProps<{ text: string }>();
</script>

<style lang="scss" scoped>
.reasoning {
    margin: 0 0 0.4rem;
    font-size: 0.85rem;

    summary {
        cursor: pointer;
        color: var(--muted);
    }
}

.reasoning-text {
    margin: 0.3rem 0 0;
    color: var(--muted);
    white-space: pre-wrap;
}
</style>
