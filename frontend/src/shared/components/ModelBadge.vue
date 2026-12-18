<template>
    <span class="model-badge">
        <span v-if="label" class="label">{{ label }}</span>
        <span class="pair" :title="`${provider} / ${model}`">
            <span class="model">{{ model }}</span>
            <span class="provider">{{ provider }}</span>
        </span>
    </span>
</template>

<script lang="ts" setup>
// A provider/model pair as a small chip with the model name leading and the
// provider muted underneath, so it reads as machine-chosen metadata next to
// the prose around it. The optional label carries the surrounding verb.
defineProps<{ provider: string; model: string; label?: string }>();
</script>

<style lang="scss" scoped>
.model-badge {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.35rem 0.4rem;
    max-width: 100%;
    min-width: 0;
    font-size: 0.78rem;
    line-height: 1.35;
    vertical-align: middle;

    .label {
        color: var(--muted);
        white-space: nowrap;
        flex-shrink: 0;
    }

    .pair {
        display: inline-flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 0.05rem;
        min-width: 0;
        max-width: 100%;
        padding: 0.25rem 0.55rem;
        border: 1px solid color-mix(in oklab, var(--accent) 28%, var(--border));
        border-radius: 0.5rem;
        background: color-mix(in oklab, var(--accent) 12%, var(--bg));
    }

    .model {
        color: var(--text);
        font-family: var(--font-mono);
        font-size: 0.78rem;
        font-weight: 500;
        overflow-wrap: anywhere;
    }

    .provider {
        color: color-mix(in oklab, var(--muted) 80%, transparent);
        font-family: var(--font-mono);
        font-size: 0.65rem;
        line-height: 1.2;
        overflow-wrap: anywhere;
    }
}
</style>
