<template>
    <TransitionGroup name="toast" tag="div" class="toast-host">
        <div
            v-for="toast in toasts"
            :key="toast.id"
            class="toast"
            :class="toast.tone"
            :role="toast.tone === 'error' ? 'alert' : 'status'"
        >
            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                <template v-if="toast.tone === 'success'">
                    <path d="M4 12.5l5 5L20 6.5" />
                </template>
                <template v-else>
                    <circle cx="12" cy="12" r="9" />
                    <path d="M12 7.5v5.5" />
                    <path d="M12 16.5h.01" />
                </template>
            </svg>
            <span class="text">{{ toast.text ?? t(toast.key) }}</span>
            <button v-if="toast.action" class="action" @click="runToastAction(toast)">
                {{ t(toast.action.labelKey) }}
            </button>
            <button class="close" :aria-label="t('page.close')" @click="dismissToast(toast.id)">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M18 6L6 18M6 6l12 12" /></svg>
            </button>
            <!-- The undo window draining: pure CSS countdown under the row -->
            <div
                v-if="toast.durationMs"
                class="timer"
                :style="{ 'animation-duration': `${toast.durationMs}ms` }"
                aria-hidden="true"
            ></div>
        </div>
    </TransitionGroup>
</template>

<script lang="ts" setup>
// Single global toast host, mounted once from AppLayout. Success toasts
// clear themselves quickly; errors stay long enough to read and can always
// be dismissed. Tone shows as a green/orange tint, backed by icon shape and
// words so color is never the only signal. A toast with an action (the
// delete-undo) also shows its button and a countdown bar for the window.
import { dismissToast, runToastAction, useToasts } from "@/shared/composables/useToast";
import { t } from "@/i18n";

const toasts = useToasts();
</script>

<style lang="scss" scoped>
.toast-host {
    position: fixed;
    bottom: calc(1rem + env(safe-area-inset-bottom, 0px));
    right: 1rem;
    z-index: 150;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.4rem;
    pointer-events: none;
}

.toast {
    pointer-events: auto;
    position: relative;
    overflow: hidden;
    display: flex;
    align-items: center;
    gap: 0.55rem;
    max-width: min(26rem, calc(100vw - 2rem));
    padding: 0.55rem 0.45rem 0.55rem 0.7rem;
    border: 1px solid;
    border-radius: 0.75rem;
    color: var(--text);
    font-size: 0.85rem;

    .icon {
        width: 1.3rem;
        height: 1.3rem;
        flex-shrink: 0;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .text {
        overflow-wrap: anywhere;
    }

    // Success is green, error is its orange, on a faint tint of the same hue:
    // the tone reads instantly instead of hiding in one small icon.
    &.success {
        background: color-mix(in srgb, var(--ok) 14%, var(--raised));
        border-color: color-mix(in srgb, var(--ok) 45%, transparent);

        .icon {
            color: var(--ok);
        }
    }

    &.error {
        background: color-mix(in srgb, var(--danger) 14%, var(--raised));
        border-color: color-mix(in srgb, var(--danger) 45%, transparent);

        .icon {
            color: var(--danger);
        }
    }
}

.close {
    display: grid;
    place-items: center;
    width: 1.5rem;
    height: 1.5rem;
    flex-shrink: 0;
    margin-right: -0.05rem;
    border: none;
    border-radius: 0.35rem;
    background: none;
    color: color-mix(in srgb, var(--text) 55%, transparent);
    cursor: pointer;

    .icon {
        width: 0.7rem;
        height: 0.7rem;
        stroke-width: 2.5;
    }

    &:hover {
        color: var(--text);
    }

    // Comfortable target under fingers
    @media (pointer: coarse) {
        width: 2.25rem;
        height: 2.25rem;

        .icon {
            width: 0.85rem;
            height: 0.85rem;
        }
    }
}

// The undo button, text-only so it reads as part of the sentence.
.action {
    flex-shrink: 0;
    border: none;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    padding: 0.3rem 0.45rem;
    border-radius: 0.35rem;

    &:hover {
        background: var(--hover);
    }

    // Comfortable target under fingers
    @media (pointer: coarse) {
        padding: 0.6rem 0.7rem;
    }
}

// The undo window draining away: a thin bar under the row, animating from
// full width to nothing over the toast's own duration.
.timer {
    position: absolute;
    inset-block-end: 0;
    inset-inline-start: 0;
    height: 2px;
    width: 100%;
    background: currentColor;
    opacity: 0.4;
    animation: toast-drain linear forwards;
}

@keyframes toast-drain {
    from {
        width: 100%;
    }
    to {
        width: 0%;
    }
}

@media (prefers-reduced-motion: reduce) {
    .timer {
        display: none;
    }
}

// Micro transitions only: a short fade on entry, settle for reflows.
.toast-enter-active {
    transition: opacity 0.15s ease-out;
}

.toast-enter-from {
    opacity: 0;
}

.toast-leave-active {
    position: absolute;
    transition: opacity 0.15s ease-out;
}

.toast-leave-to {
    opacity: 0;
}

.toast-move {
    transition: transform 0.15s ease-out;
}

@media (prefers-reduced-motion: reduce) {
    .toast-enter-active,
    .toast-leave-active,
    .toast-move {
        transition: none;
    }
}
</style>
