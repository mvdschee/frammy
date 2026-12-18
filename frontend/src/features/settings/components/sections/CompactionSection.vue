<template>
    <section class="compaction">
        <h3 class="block-title">{{ t("settings.compactionTitle") }}</h3>
        <p class="section-hint">{{ t("settings.compactionSectionHint") }}</p>
        <div class="row">
            <div class="copy">
                <span class="label">{{ t("settings.backgroundCompaction") }}</span>
                <span class="hint">{{ t("settings.backgroundCompactionHint") }}</span>
            </div>
            <button
                class="toggle"
                role="switch"
                :aria-checked="allowed"
                :aria-label="t('settings.backgroundCompaction')"
                @click="toggle"
            >
                <span class="track" aria-hidden="true"><span class="thumb" /></span>
            </button>
        </div>
    </section>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { t } from "@/i18n";
import { backgroundCompaction, saveBackgroundCompaction } from "@/features/settings/api/userSettings";
import { toastError, toastSuccess } from "@/shared/composables/useToast";

// The stored choice, refreshed from the document each time the section
// mounts: other devices may have flipped it since.
const allowed = ref(backgroundCompaction());

// Optimistic like the language pick: applied locally first, a failed write
// rolls the switch back and the server keeps the previous value.
async function toggle(): Promise<void> {
    const next = !allowed.value;
    allowed.value = next;
    try {
        await saveBackgroundCompaction(next);
        toastSuccess("settings.saved");
    } catch {
        allowed.value = !next;
        toastError("settings.saveFailed");
    }
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.section-hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.4rem;
}

.row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.6rem 0;
}

.copy {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    min-width: 0;
}

.label {
    font-size: 0.9rem;
    color: var(--text);
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
}

// On/off switch, the same pill the provider forms use: the state is the
// track color plus position, never color alone.
.toggle {
    display: inline-flex;
    align-items: center;
    border: none;
    background: none;
    padding: 0;
    cursor: pointer;
    font: inherit;
    flex-shrink: 0;

    .track {
        position: relative;
        width: 2.2rem;
        height: 1.25rem;
        border-radius: 999px;
        background: var(--bg);
        border: 1px solid var(--border);
        transition:
            background 0.15s ease-out,
            border-color 0.15s ease-out;
    }

    .thumb {
        position: absolute;
        top: 2px;
        left: 2px;
        width: 0.85rem;
        height: 0.85rem;
        border-radius: 50%;
        background: var(--muted);
        transition:
            transform 0.15s ease-out,
            background 0.15s ease-out;
    }

    &[aria-checked="true"] {
        .track {
            background: var(--accent);
            border-color: var(--accent);
        }

        .thumb {
            transform: translateX(0.95rem);
            background: var(--text);
        }
    }

    // Larger touch target with the pointer cursor
    @media (pointer: coarse) {
        .track {
            width: 2.75rem;
            height: 1.55rem;
        }

        .thumb {
            width: 1.15rem;
            height: 1.15rem;
            top: 3px;
        }

        &[aria-checked="true"] .thumb {
            transform: translateX(1.2rem);
        }
    }
}
</style>
