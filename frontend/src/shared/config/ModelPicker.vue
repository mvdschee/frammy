<template>
    <details class="picker">
        <summary>{{ provider }} · {{ model || t("settings.modelPlaceholder") }}</summary>
        <div class="panel">
            <label>
                <span>{{ t("settings.provider") }}</span>
                <input v-model="provider" />
            </label>
            <label>
                <span>{{ t("settings.model") }}</span>
                <input v-model="model" />
            </label>
        </div>
    </details>
</template>

<script lang="ts" setup>
import { useSettings } from "./settings";
import { t } from "@/i18n";

const { provider, model } = useSettings();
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

            input {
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
