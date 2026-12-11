<template>
    <div class="api-keys">
        <h3 class="block-title">{{ t("settings.apiKeys") }}</h3>
        <p class="intro">{{ t("page.settingsIntro") }}</p>

        <template v-if="loaded">
            <section v-for="option in PROVIDER_OPTIONS" :key="option.id" class="provider">
                <div class="provider-head">
                    <span class="label">{{ option.label }}</span>
                    <span v-if="isSet(option.id)" class="set">{{ t("page.keySet") }}</span>
                </div>

                <!-- Key stored: masked placeholder, never the real value -->
                <template v-if="isSet(option.id) && editing !== option.id">
                    <div class="row">
                        <span class="masked">••••••••</span>
                        <button class="secondary" @click="startEdit(option.id)">{{ t("page.editKey") }}</button>
                        <button class="ghost" :disabled="busy[option.id]" @click="remove(option.id)">
                            {{ t("page.removeKey") }}
                        </button>
                    </div>
                </template>

                <!-- No key yet, or editing: input form -->
                <template v-else>
                    <div class="row">
                        <input
                            v-model="keys[option.id]"
                            type="password"
                            :placeholder="t('page.keyPlaceholder')"
                            autocomplete="off"
                            @keyup.enter="save(option.id)"
                            @keyup.escape="cancelEdit(option.id)"
                        />
                        <button
                            class="primary"
                            :disabled="busy[option.id] || !keys[option.id]"
                            @click="save(option.id)"
                        >
                            {{ t("page.saveKey") }}
                        </button>
                        <button v-if="editing === option.id" class="ghost" @click="cancelEdit(option.id)">
                            {{ t("page.cancel") }}
                        </button>
                    </div>
                </template>
            </section>
        </template>

        <!-- Status is loading: hold the provider rows until it lands -->
        <p v-else class="note">{{ t("page.loading") }}</p>
        <p v-if="failed" role="alert" class="note">{{ t("page.keyStatusFailed") }}</p>
        <p v-if="saveError" role="alert" class="note">{{ saveError }}</p>

        <p class="note">{{ t("page.keyPersonal") }}</p>
    </div>
</template>

<script lang="ts" setup>
import { onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import * as adminApi from "@/features/admin/api/admin";
import { PROVIDER_OPTIONS } from "@/features/admin/constants";

// Per-account provider keys. The backend only reports presence (never the
// key value), so a stored key shows as masked dots.
const keys = reactive<Record<string, string>>({});
const busy = reactive<Record<string, boolean>>({});
const setProviders = ref<string[]>([]);
const editing = ref<string | null>(null);
const loaded = ref(false);
const failed = ref(false);
const saveError = ref("");

// Keys are loaded when the section mounts; the modal re-creates it on every
// open, so the status is always fresh. Rows stay hidden until the status
// lands, so unset providers don't flash as "no key".
onMounted(async () => {
    try {
        const status = await adminApi.listKeys();
        setProviders.value = status.filter((s) => s.set).map((s) => s.provider);
    } catch {
        // Keys can still be set without knowing which are already stored
        failed.value = true;
    } finally {
        loaded.value = true;
    }
});

function isSet(provider: string): boolean {
    return setProviders.value.includes(provider);
}

function startEdit(provider: string): void {
    keys[provider] = "";
    editing.value = provider;
}

function cancelEdit(provider: string): void {
    keys[provider] = "";
    // An unset provider keeps its (empty) input row; a set one returns to masked.
    if (isSet(provider)) editing.value = null;
}

async function save(provider: string): Promise<void> {
    busy[provider] = true;
    saveError.value = "";
    try {
        await adminApi.setKey(provider, keys[provider]);
        if (!isSet(provider)) setProviders.value.push(provider);
        keys[provider] = "";
        editing.value = null;
    } catch {
        // The typed value stays in the field for another try
        saveError.value = t("page.keySaveFailed");
    } finally {
        busy[provider] = false;
    }
}

async function remove(provider: string): Promise<void> {
    busy[provider] = true;
    saveError.value = "";
    try {
        await adminApi.deleteKey(provider);
        setProviders.value = setProviders.value.filter((p) => p !== provider);
    } catch {
        saveError.value = t("page.keySaveFailed");
    } finally {
        busy[provider] = false;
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

.intro {
    color: var(--muted);
    margin: 0 0 0.6rem;
    font-size: 0.85rem;
}

.provider {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 0.9rem;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    margin-bottom: 0.6rem;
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
    align-items: center;

    .masked {
        flex: 1;
        color: var(--muted);
        letter-spacing: 0.15rem;
    }

    input {
        flex: 1;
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

.primary {
    background: var(--accent);
    border: none;
    color: var(--text);
    padding: 0.55rem 0.9rem;
    border-radius: 0.4rem;
    font: inherit;
    cursor: pointer;

    &:active:not(:disabled) {
        background: color-mix(in oklab, var(--accent) 80%, black);
    }

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.secondary {
    background: var(--raised);
    border: 1px solid var(--border);
    color: var(--text);
    padding: 0.55rem 0.9rem;
    border-radius: 0.4rem;
    font: inherit;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }

    &:active {
        background: var(--border);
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
