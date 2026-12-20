<template>
    <section class="tasks">
        <h3 class="block-title">{{ t("settings.taskTitle") }}</h3>
        <p class="section-hint">{{ t("settings.taskSectionHint") }}</p>

        <!-- The badge follows the toggle: with local tasks on, tasks run on
             the local provider's model, not the default provider's. -->
        <template v-if="effectiveModel">
            <div class="row">
                <div class="copy">
                    <span class="label">{{ t("settings.taskModel") }}</span>
                    <span class="hint">
                        {{ t(local ? "settings.localTasksHint" : "settings.taskModelRule") }}
                    </span>
                </div>
                <ModelBadge :provider="effectiveModel.provider" :model="effectiveModel.model" />
            </div>
        </template>
        <p v-else-if="defaultProvider && !local" class="hint">
            {{ t("settings.taskFallback").replace("{p}", defaultProvider) }}
        </p>

        <!-- Shown only when the admin has allowed a local model (the local
             provider is enabled with a task model picked): otherwise this
             would be an option that can never work. -->
        <div v-if="localAllowed" class="row">
            <div class="copy">
                <span class="label">{{ t("settings.localTasks") }}</span>
                <span class="hint">{{ t("settings.localTasksHint") }}</span>
            </div>
            <button
                class="toggle"
                role="switch"
                :aria-checked="local"
                :aria-label="t('settings.localTasks')"
                @click="toggleLocal"
            >
                <span class="track" aria-hidden="true"><span class="thumb" /></span>
            </button>
        </div>

        <div class="row">
            <div class="copy">
                <span class="label">{{ t("settings.backgroundMemories") }}</span>
                <span class="hint">{{ t("settings.backgroundMemoriesHint") }}</span>
            </div>
            <button
                class="toggle"
                role="switch"
                :aria-checked="memories"
                :aria-label="t('settings.backgroundMemories')"
                @click="toggleMemories"
            >
                <span class="track" aria-hidden="true"><span class="thumb" /></span>
            </button>
        </div>
        <p v-if="memories" class="hint run-status" :class="{ failed: Boolean(run?.last_error) }">
            {{ runStatusLine }}
        </p>
    </section>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import {
    backgroundMemories,
    localTasks,
    saveBackgroundMemories,
    saveLocalTasks,
    useSettings,
} from "@/features/settings/api/userSettings";
import { getSettings } from "@/features/admin/api/settings";
import { memoryRuns, type MemoryRunStatusDto } from "@/features/personality/api/memories";
import ModelBadge from "@/shared/components/ModelBadge.vue";
import { toastError, toastSuccess } from "@/shared/composables/useToast";

// The stored choice, refreshed from the document each time the section
// mounts: other devices may have flipped it since.
const local = ref(localTasks());

// Background memory extraction: the stored choice, plus the job's status
// line once the toggle is on. A fetch failure reads as "never ran" — the
// status is a glance, not critical data.
const memories = ref(backgroundMemories());
const run = ref<MemoryRunStatusDto | null>(null);

// The task model of the default provider — the one the account's chats
// usually run on — straight from the instance settings. Chats on other
// providers use their own provider's model or their own model; the rule text
// under the row says so.
const { provider: defaultProvider } = useSettings();
const taskModel = ref<string | null>(null);
// The local provider with a task model picked: the gate for the toggle, and
// the badge's provider while the toggle is on.
const localAllowed = ref(false);
const localTaskModel = ref<string | null>(null);

// What the tasks actually run on right now, mirroring the server's
// resolution: the local provider's task model while the toggle is on, else
// the default provider's task model.
const effectiveModel = computed(() => {
    if (local.value && localAllowed.value && localTaskModel.value) {
        return { provider: "local", model: localTaskModel.value };
    }
    if (defaultProvider.value && taskModel.value) {
        return { provider: defaultProvider.value, model: taskModel.value };
    }
    return null;
});

onMounted(() => {
    void getSettings()
        .then((saved) => {
            taskModel.value =
                saved.providers.find((p) => p.provider === defaultProvider.value && p.enabled)?.task_model ?? null;
            const localProvider = saved.providers.find((p) => p.provider === "local");
            localAllowed.value = Boolean(localProvider?.enabled && localProvider.task_model);
            localTaskModel.value = localProvider?.task_model ?? null;
        })
        .catch(() => {
            taskModel.value = null;
            localAllowed.value = false;
            localTaskModel.value = null;
        });
    void memoryRuns()
        .then((status) => (run.value = status))
        .catch(() => (run.value = null));
});

// Optimistic like the language pick: applied locally first, a failed write
// rolls the switch back and the server keeps the previous value.
async function toggleLocal(): Promise<void> {
    const next = !local.value;
    local.value = next;
    try {
        await saveLocalTasks(next);
        toastSuccess("settings.saved");
    } catch {
        local.value = !next;
        toastError("settings.saveFailed");
    }
}

// Same optimistic pattern for the background-memory toggle; switching on
// also (re)fetches the job's status so the line below appears immediately.
async function toggleMemories(): Promise<void> {
    const next = !memories.value;
    memories.value = next;
    try {
        await saveBackgroundMemories(next);
        toastSuccess("settings.saved");
        if (next) {
            void memoryRuns()
                .then((status) => (run.value = status))
                .catch(() => (run.value = null));
        }
    } catch {
        memories.value = !next;
        toastError("settings.saveFailed");
    }
}

const language = useLang();
const timeFormat = computed(
    () =>
        new Intl.DateTimeFormat(language.value, {
            month: "short",
            day: "numeric",
            hour: "2-digit",
            minute: "2-digit",
        }),
);

// One line under the toggle: never ran, last success, or the last attempt's
// failure. The job skips a failed day and retries tomorrow, so the error is
// transient by design.
const runStatusLine = computed(() => {
    if (!run.value || !run.value.last_attempt_at) return t("settings.memoriesRunNever");
    const attempt = timeFormat.value.format(new Date(run.value.last_attempt_at));
    if (run.value.last_error) {
        return t("settings.memoriesRunFailed").replace("{time}", attempt) + " " + run.value.last_error;
    }
    if (!run.value.last_success_at) return t("settings.memoriesRunNever");
    return t("settings.memoriesRunOk").replace("{time}", attempt);
});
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

.hint {
    color: var(--muted);
    font-size: 0.8rem;
}

// The background-memory job's status line; a failure is highlighted because
// it means nothing was collected today.
.run-status {
    margin: 0;

    &.failed {
        color: var(--hz-2);
    }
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
