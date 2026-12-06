<template>
    <main class="welcome-page">
        <div class="col">
            <h1 class="title"><span class="glyph">⌾</span>{{ t("welcome.title") }}</h1>
            <p class="intro">{{ t("welcome.intro") }}</p>

            <label class="field">
                <span>{{ t("settings.provider") }}</span>
                <select v-model="provider">
                    <option v-for="option in PROVIDER_OPTIONS" :key="option.id" :value="option.id">
                        {{ option.label }}
                    </option>
                </select>
            </label>

            <label class="field">
                <span>{{ t("settings.model") }}</span>
                <input v-model="model" type="text" :placeholder="t('welcome.modelPlaceholder')" />
            </label>

            <p class="note">{{ t("welcome.keyNote") }}</p>

            <div class="actions">
                <button class="ghost" @click="skip">{{ t("welcome.skip") }}</button>
                <button class="primary" :disabled="!model" @click="enter">{{ t("welcome.enter") }}</button>
            </div>
        </div>
    </main>
</template>

<script lang="ts" setup>
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { dismissWelcome } from "@/app/router";
import { useSettings } from "@/shared/config/settings";
import { PROVIDER_OPTIONS } from "../constants";

const { provider, model, setModelSettings } = useSettings();
const router = useRouter();

// v-model writes the shared settings refs directly (localStorage-backed).

// Router navigation; the guard owns the welcome state (dismissed flag).
function enter(): void {
    setModelSettings({ provider: provider.value, model: model.value });
    dismissWelcome();
    void router.push("/");
}

function skip(): void {
    dismissWelcome();
    void router.push("/");
}
</script>

<style lang="scss" scoped>
.welcome-page {
    height: 100vh;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
}

.col {
    width: 26rem;
    max-width: 100%;
    display: flex;
    flex-direction: column;
    gap: 1.1rem;
}

.title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2rem;
    margin: 0;

    .glyph {
        color: var(--accent);
        margin-right: 0.4rem;
    }
}

.intro {
    color: var(--muted);
    margin: 0;
    font-size: 0.9rem;
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.85rem;
    color: var(--muted);

    select,
    input {
        background: var(--raised);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.55rem 0.7rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }
    }
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}

.actions {
    display: flex;
    justify-content: space-between;
    margin-top: 0.4rem;
}

.primary {
    background: var(--accent);
    border: none;
    color: var(--text);
    padding: 0.55rem 0.9rem;
    font: inherit;
    cursor: pointer;

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.ghost {
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
    padding: 0.55rem 0;
}
</style>
