<template>
    <main class="settings-page">
        <div class="col">
            <h1 class="title"><span class="glyph">⌾</span>{{ t("page.settings") }}</h1>
            <p class="intro">{{ t("page.settingsIntro") }}</p>

            <section v-for="option in PROVIDER_OPTIONS" :key="option.id" class="provider">
                <div class="provider-head">
                    <span class="label">{{ option.label }}</span>
                    <span v-if="isSet(option.id)" class="set">{{ t("page.keySet") }}</span>
                </div>
                <div class="row">
                    <input
                        v-model="keys[option.id]"
                        type="password"
                        :placeholder="t('page.keyPlaceholder')"
                        autocomplete="off"
                    />
                    <button class="primary" :disabled="busy[option.id] || !keys[option.id]" @click="save(option.id)">
                        {{ t("page.saveKey") }}
                    </button>
                    <button v-if="isSet(option.id)" class="ghost" @click="remove(option.id)">
                        {{ t("page.removeKey") }}
                    </button>
                </div>
            </section>

            <p class="note">{{ t("page.keyPersonal") }}</p>
        </div>
    </main>
</template>

<script lang="ts" setup>
import { onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import * as adminApi from "../api/admin";
import { PROVIDER_OPTIONS } from "../constants";

const keys = reactive<Record<string, string>>({});
const busy = reactive<Record<string, boolean>>({});
const setProviders = ref<string[]>([]);

function isSet(provider: string): boolean {
    return setProviders.value.includes(provider);
}

onMounted(async () => {
    const status = await adminApi.listKeys().catch(() => []);
    setProviders.value = status.filter((s) => s.set).map((s) => s.provider);
});

async function save(provider: string): Promise<void> {
    busy[provider] = true;
    try {
        await adminApi.setKey(provider, keys[provider]);
        if (!isSet(provider)) setProviders.value.push(provider);
        keys[provider] = "";
    } finally {
        busy[provider] = false;
    }
}

async function remove(provider: string): Promise<void> {
    busy[provider] = true;
    try {
        await adminApi.deleteKey(provider);
        setProviders.value = setProviders.value.filter((p) => p !== provider);
    } finally {
        busy[provider] = false;
    }
}
</script>

<style lang="scss" scoped>
.settings-page {
    min-height: 100vh;
    display: flex;
    justify-content: center;
    padding: 3rem 1rem;
}

.col {
    width: 30rem;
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

.provider {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 0.9rem;
    background: var(--raised);
    border: 1px solid var(--border);
}

.provider-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;

    .label {
        font-weight: 600;
    }

    .set {
        color: var(--muted);
        font-size: 0.78rem;
    }
}

.row {
    display: flex;
    gap: 0.5rem;

    input {
        flex: 1;
        background: var(--bg);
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
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}
</style>
