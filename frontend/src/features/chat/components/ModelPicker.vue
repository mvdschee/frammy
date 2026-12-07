<template>
    <details class="picker">
        <summary>{{ provider }} · {{ model || t("settings.modelPlaceholder") }}</summary>
        <div class="panel">
            <label>
                <span>{{ t("settings.provider") }}</span>
                <select v-model="provider">
                    <option v-for="p in enabledProviders" :key="p" :value="p">{{ p }}</option>
                </select>
            </label>
            <label>
                <span>{{ t("settings.model") }}</span>
                <select v-model="model">
                    <option value="">—</option>
                    <option v-for="m in modelsFor(provider)" :key="m" :value="m">{{ m }}</option>
                </select>
            </label>
            <label>
                <span>{{ t("settings.effort") }}</span>
                <select v-model="effort">
                    <option value="">—</option>
                    <option v-for="e in EFFORTS" :key="e" :value="e">{{ e }}</option>
                </select>
            </label>
        </div>
    </details>
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
import { useSettings } from "@/shared/config/settings";
import { t } from "@/i18n";
import { getSettings, type InstanceSettingsDto } from "@/features/admin/api/settings";

const EFFORTS = ["minimal", "low", "medium", "high", "xhigh", "max"] as const;

const { provider, model, effort } = useSettings();

// The allowed set comes from the server; the picker only offers those.
const settings = ref<InstanceSettingsDto | null>(null);

void (async () => {
    try {
        settings.value = await getSettings();
    } catch {
        settings.value = null; // fall back to free choice
    }
})();

const enabledProviders = computed(
    () => settings.value?.providers.filter((p) => p.enabled).map((p) => p.provider) ?? [],
);

function modelsFor(id: string): string[] {
    return settings.value?.providers.find((p) => p.provider === id)?.models ?? [];
}
</script>

<style lang="scss" scoped>
.picker {
    position: relative;

    summary {
        list-style: none;
        cursor: pointer;
        font-size: 0.85rem;
        color: var(--muted);
        padding: 0.3rem 0.5rem;
        border-radius: 0.4rem;

        &::-webkit-details-marker {
            display: none;
        }

        &:hover {
            background: var(--hover, rgba(255, 255, 255, 0.06));
        }
    }

    .panel {
        position: absolute;
        bottom: calc(100% + 0.4rem);
        left: 0;
        z-index: 10;
        display: flex;
        flex-direction: column;
        gap: 0.6rem;
        width: 18rem;
        padding: 0.8rem;
        border: 1px solid var(--border);
        border-radius: 0.75rem;
        background: var(--raised);

        label {
            display: flex;
            flex-direction: column;
            gap: 0.25rem;
            font-size: 0.8rem;

            span {
                color: var(--muted);
            }

            select {
                padding: 0.4rem 0.5rem;
                border: 1px solid var(--border);
                border-radius: 0.4rem;
                background: var(--bg);
                color: var(--text);
                font: inherit;
            }
        }
    }
}
</style>
