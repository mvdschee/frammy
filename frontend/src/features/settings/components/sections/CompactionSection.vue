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

        <!-- Status: whether the background (or manual) compaction actually
             ran — the most recent runs, newest first. -->
        <p class="status-title">{{ t("settings.compactionStatusTitle") }}</p>
        <ul v-if="runs.length" class="runs">
            <li v-for="run in runs" :key="`${run.conversation_id}-${run.created_at}`">
                <span class="run-title">{{ run.conversation_title ?? t("settings.untitledChat") }}</span>
                <span class="run-meta">
                    {{ formatTime(run.created_at) }} · {{ formatTokenCount(run.tokens_before) }} →
                    {{ formatTokenCount(run.tokens_after) }}
                </span>
            </li>
        </ul>
        <p v-else class="hint">{{ t("settings.compactionStatusEmpty") }}</p>
    </section>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { formatTokenCount } from "@/shared/utils";
import type { CompactionRun } from "@/features/chat/api/chat";
import { recentCompactions } from "@/features/chat/api/chat";
import { backgroundCompaction, saveBackgroundCompaction } from "@/features/settings/api/userSettings";
import { toastError, toastSuccess } from "@/shared/composables/useToast";

// The stored choice, refreshed from the document each time the section
// mounts: other devices may have flipped it since.
const allowed = ref(backgroundCompaction());

// The most recent runs across the account's conversations; a fetch failure
// reads as "nothing yet" rather than an error — the list is a status glance,
// not critical data.
const runs = ref<CompactionRun[]>([]);

onMounted(() => {
    void recentCompactions()
        .then((recent) => (runs.value = recent))
        .catch(() => (runs.value = []));
});

const language = useLang();
const dateFormat = computed(
    () =>
        new Intl.DateTimeFormat(language.value, {
            month: "short",
            day: "numeric",
            hour: "2-digit",
            minute: "2-digit",
        }),
);
function formatTime(iso: string): string {
    return dateFormat.value.format(new Date(iso));
}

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
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.6rem 0;
}

.copy {
    flex: 1 1 14rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    min-width: 0;
}

.label {
    font-size: 0.9rem;
    color: var(--text);
}

.status-title {
    font-size: 0.9rem;
    color: var(--text);
    margin: 0.8rem 0 0;
}

.runs {
    list-style: none;
    margin: 0.2rem 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;

    li {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 0.2rem 1rem;
        padding: 0.35rem 0;
        font-size: 0.85rem;
        border-bottom: 1px solid var(--border);

        &:last-child {
            border-bottom: none;
        }
    }

    .run-title {
        color: var(--text);
        overflow-wrap: anywhere;
    }

    .run-meta {
        color: var(--muted);
        white-space: nowrap;
    }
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
