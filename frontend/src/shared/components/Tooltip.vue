<template>
    <span class="tooltip-wrap">
        <slot />
        <span class="bubble" :class="align" role="tooltip">{{ label }}</span>
    </span>
</template>

<script setup lang="ts">
// Generic hover tooltip: wraps its trigger in a positioned span and shows a
// custom bubble above it — never the browser default `title`. The label is
// plain text; newlines become line breaks. Shows on hover and keyboard
// focus-within, so the content stays reachable without a pointer.
withDefaults(defineProps<{ label: string; align?: "start" | "center" | "end" }>(), {
    align: "center",
});
</script>

<style lang="scss" scoped>
.tooltip-wrap {
    position: relative;
    display: inline-flex;

    .bubble {
        position: absolute;
        bottom: calc(100% + 0.5rem);
        left: 50%;
        transform: translateX(-50%) translateY(0.25rem);
        z-index: 20;
        max-width: 24rem;
        padding: 0.45rem 0.7rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        background: var(--raised, var(--bg));
        color: var(--text);
        font-size: 0.78rem;
        line-height: 1.4;
        width: max-content;
        white-space: pre-line;
        text-align: center;
        box-shadow: 0 4px 16px rgb(0 0 0 / 0.35);
        opacity: 0;
        pointer-events: none;
        transition:
            opacity 0.12s ease,
            transform 0.12s ease;

        &.start {
            left: 0;
            transform: translateY(0.25rem);
        }

        &.end {
            left: auto;
            right: 0;
            transform: translateY(0.25rem);
        }
    }

    &:hover .bubble,
    &:focus-within .bubble {
        opacity: 1;
        transform: translateX(-50%) translateY(0);

        &.start,
        &.end {
            transform: translateY(0);
        }
    }
}
</style>
