<template>
    <p v-if="message" class="status-note" :class="tone" :role="tone === 'error' ? 'alert' : 'status'">
        <svg v-if="tone !== 'busy'" class="icon" viewBox="0 0 24 24" aria-hidden="true">
            <template v-if="tone === 'success'">
                <path d="M4 12.5l5 5L20 6.5" />
            </template>
            <template v-else-if="tone === 'warning'">
                <path d="M12 4 3 20h18L12 4Z" />
                <path d="M12 10v4.5" />
                <path d="M12 17.5h.01" />
            </template>
            <template v-else>
                <circle cx="12" cy="12" r="9" />
                <path d="M12 7.5v5.5" />
                <path d="M12 16.5h.01" />
            </template>
        </svg>
        <span class="text">{{ message }}</span>
    </p>
</template>

<script lang="ts" setup>
// Shared inline note, replacing the per-section error <p> pattern. The
// caller renders the message (t(key), or composed text with a detail); the
// tone picks role, icon and surface: a tinted panel with a ring, so the
// state reads as a note rather than a color change. Error announces as an
// alert, the rest politely.
withDefaults(
    defineProps<{
        message?: string | null;
        tone?: "error" | "warning" | "success" | "busy";
    }>(),
    {
        message: null,
        tone: "error",
    },
);
</script>

<style lang="scss" scoped>
.status-note {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
    margin: 0.4rem 0 0;
    padding: 0.45rem 0.6rem;
    font-size: 0.85rem;
    border-radius: 0.5rem;

    .icon {
        width: 1rem;
        height: 1rem;
        flex-shrink: 0;
        margin-top: 0.1rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    &.error {
        color: var(--danger);
        background: color-mix(in srgb, var(--danger) 10%, transparent);
        border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    }

    &.warning {
        color: var(--warning);
        background: color-mix(in srgb, var(--warning) 10%, transparent);
        border: 1px solid color-mix(in srgb, var(--warning) 40%, transparent);
    }

    &.success {
        color: var(--hz-2);
        background: color-mix(in srgb, var(--hz-2) 10%, transparent);
        border: 1px solid color-mix(in srgb, var(--hz-2) 40%, transparent);
    }

    &.busy {
        color: var(--muted);
        border: 1px solid var(--border);
    }
}
</style>
