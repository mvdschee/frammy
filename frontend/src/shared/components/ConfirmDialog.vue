<template>
    <Teleport to="body">
        <Transition name="modal">
            <div v-if="open" class="overlay" @click.self="cancel">
                <div ref="panel" class="panel" role="dialog" aria-modal="true" tabindex="-1" :aria-label="title">
                    <h2 class="title">{{ title }}</h2>
                    <p class="body">{{ body }}</p>
                    <div class="actions">
                        <button class="cancel" @click="cancel">{{ cancelLabel }}</button>
                        <button class="confirm" @click="confirm">{{ confirmLabel }}</button>
                    </div>
                </div>
            </div>
        </Transition>
    </Teleport>
</template>

<script lang="ts" setup>
// Small confirm dialog for destructive bulk actions (the delete-undo stays
// single-click; this is only for batches). Focus is trapped like the
// settings modal, and the trigger gets it back on close.
import { nextTick, onUnmounted, ref, watch } from "vue";

const open = defineModel<boolean>("open", { default: false });
defineProps<{ title: string; body: string; confirmLabel: string; cancelLabel: string }>();
const emit = defineEmits<{ confirm: [] }>();

const panel = ref<HTMLElement | null>(null);
let lastActive: HTMLElement | null = null;

watch(open, (isOpen) => {
    if (isOpen) {
        lastActive = document.activeElement as HTMLElement | null;
        nextTick(() => panel.value?.focus());
    } else {
        lastActive?.focus();
        lastActive = null;
    }
});

onUnmounted(() => lastActive?.focus());

function cancel(): void {
    open.value = false;
}

function confirm(): void {
    open.value = false;
    emit("confirm");
}

function onKeydown(event: KeyboardEvent): void {
    if (!open.value || !panel.value) return;
    if (event.key === "Escape") {
        cancel();
        return;
    }
    if (event.key !== "Tab") return;
    const focusables = Array.from(
        panel.value.querySelectorAll<HTMLElement>(
            'button, input, select, textarea, a[href], [tabindex]:not([tabindex="-1"])',
        ),
    ).filter((el) => !el.hasAttribute("disabled"));
    if (focusables.length === 0) {
        event.preventDefault();
        return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const current = document.activeElement;
    if (event.shiftKey && (current === first || current === panel.value)) {
        event.preventDefault();
        last.focus();
    } else if (!event.shiftKey && current === last) {
        event.preventDefault();
        first.focus();
    }
}

window.addEventListener("keydown", onKeydown);
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<style lang="scss" scoped>
.overlay {
    position: fixed;
    inset: 0;
    z-index: 120;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgb(0 0 0 / 0.5);
    padding: 1rem;
}

.panel {
    width: 24rem;
    max-width: 100%;
    padding: 1.2rem 1.4rem;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 8px 32px rgb(0 0 0 / 0.35);

    &:focus {
        outline: none;
    }
}

.title {
    margin: 0 0 0.4rem;
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.3rem;
}

.body {
    margin: 0 0 1.1rem;
    color: var(--muted);
    font-size: 0.9rem;
}

.actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;

    button {
        padding: 0.5rem 0.9rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        background: none;
        color: var(--text);
        font: inherit;
        font-weight: 600;
        cursor: pointer;

        &:hover {
            background: var(--hover);
        }
    }

    .confirm {
        border-color: transparent;
        background: var(--danger);
        color: var(--bg);

        &:hover {
            background: color-mix(in oklab, var(--danger) 85%, black);
        }
    }
}

// Same functional entrance as the settings modal.
.modal-enter-active,
.modal-leave-active {
    transition: opacity 0.14s ease;
}

.modal-enter-from,
.modal-leave-to {
    opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
    .modal-enter-active,
    .modal-leave-active {
        transition: none;
    }
}
</style>
