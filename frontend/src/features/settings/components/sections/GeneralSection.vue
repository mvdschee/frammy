<template>
    <section class="general">
        <h3 class="block-title">{{ t("settings.general") }}</h3>

        <div class="row">
            <div class="copy">
                <span class="label">{{ t("settings.generalModel") }}</span>
                <span class="hint">{{ t("settings.defaultForNewChatsHint") }}</span>
            </div>
            <ModelPicker inline />
        </div>

        <!-- Read-only: the admin sets the task model per provider; the
             account's pick follows the default provider (or the local
             provider while local tasks are on). -->
        <div class="row">
            <div class="copy">
                <span class="label">{{ t("settings.taskModel") }}</span>
                <span class="hint">
                    {{ t(local && effectiveModel ? "settings.localTasksHint" : "settings.taskModelRule") }}
                </span>
            </div>
            <ModelBadge v-if="effectiveModel" :provider="effectiveModel.provider" :model="effectiveModel.model" />
            <span v-else class="unset">{{ t("settings.taskUnset") }}</span>
        </div>
        <p v-if="!effectiveModel && defaultProvider && !local" class="fallback">
            {{ t("settings.taskFallback").replace("{p}", defaultProvider) }}
        </p>

        <!-- Placeholder until the admin side can provide image models. -->
        <div class="row">
            <div class="copy">
                <span class="label">{{ t("settings.imageModel") }}</span>
                <span class="hint">{{ t("settings.imageModelHint") }}</span>
            </div>
            <span class="unavailable" aria-disabled="true">{{ t("settings.imageModelUnavailable") }}</span>
        </div>
    </section>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import { t } from "@/i18n";
import { localTasks, useSettings } from "@/features/settings/api/userSettings";
import { getSettings, type SettingsDto } from "@/features/admin/api/settings";
import ModelBadge from "@/shared/components/ModelBadge.vue";
import ModelPicker from "@/shared/components/ModelPicker.vue";

const { provider: defaultProvider } = useSettings();
const local = computed(() => localTasks());

const settings = ref<SettingsDto | null>(null);
onMounted(() => {
    void getSettings()
        .then((saved) => (settings.value = saved))
        .catch(() => (settings.value = null));
});

// What the background tasks actually run on, mirroring the server's
// resolution (`resolve_task_model`): the local provider's task model while
// local tasks are on, else the default provider's task model.
const effectiveModel = computed(() => {
    if (local.value) {
        const localProvider = settings.value?.providers.find((p) => p.provider === "local");
        if (localProvider?.enabled && localProvider.task_model) {
            return { provider: "local", model: localProvider.task_model };
        }
        return null;
    }
    if (!defaultProvider.value) return null;
    const task = settings.value?.providers.find((p) => p.provider === defaultProvider.value && p.enabled)?.task_model;
    return task ? { provider: defaultProvider.value, model: task } : null;
});
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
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

.fallback {
    color: var(--muted);
    font-size: 0.8rem;
    margin: -0.2rem 0 0.4rem;
}

.unset,
.unavailable {
    color: var(--muted);
    font-size: 0.78rem;
    padding: 0.25rem 0.55rem;
    border: 1px dashed var(--border);
    border-radius: 0.5rem;
    white-space: nowrap;
}
</style>
