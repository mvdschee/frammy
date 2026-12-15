<template>
    <div class="api-keys">
        <h3 class="block-title">{{ t("settings.apiKeys") }}</h3>
        <p class="intro">{{ t("page.settingsIntro") }}</p>

        <template v-if="loaded">
            <!-- One compact row per provider; entering a key is a mode of the
                 row, so the list scales without stacking a card per provider. -->
            <section class="providers">
                <div v-for="option in PROVIDER_OPTIONS" :key="option.id" class="provider">
                    <div class="head">
                        <span class="name">{{ option.label }}</span>
                        <span class="state" :class="stateClass(option.id)">
                            <span class="dot" aria-hidden="true" />
                            {{ statusText(option.id) }}
                        </span>
                    </div>

                    <div v-if="isSet(option.id) && editing !== option.id" class="row">
                        <span class="key mono">{{ masked(option.id) }}</span>
                        <button class="btn btn-secondary" @click="startEdit(option.id)">{{ t("page.editKey") }}</button>
                        <button class="btn btn-tertiary" :disabled="busy[option.id]" @click="remove(option.id)">
                            {{ t("page.removeKey") }}
                        </button>
                    </div>

                    <div v-else class="row">
                        <input
                            v-model="keys[option.id]"
                            type="password"
                            :placeholder="t('page.keyPlaceholder')"
                            :aria-label="t('page.keyPlaceholder') + ' — ' + option.label"
                            autocomplete="off"
                            :disabled="busy[option.id]"
                            @keyup.enter="save(option.id)"
                            @keyup.escape="cancelEdit(option.id)"
                        />
                        <button
                            class="btn btn-primary"
                            :disabled="busy[option.id] || !keys[option.id]?.trim()"
                            :title="t('page.saveKey')"
                            @click="save(option.id)"
                        >
                            {{ t("page.saveKey") }}
                        </button>
                        <button v-if="isSet(option.id)" class="btn btn-tertiary" @click="cancelEdit(option.id)">
                            {{ t("page.cancel") }}
                        </button>
                    </div>

                    <StatusNote :message="error(option.id) ?? null" />
                </div>
            </section>
        </template>

        <p v-else class="note">{{ t("page.loading") }}</p>
    </div>
</template>

<script lang="ts" setup>
import { onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import { toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import * as adminApi from "@/features/admin/api/admin";
import { PROVIDER_OPTIONS } from "@/features/admin/constants";

// Per-account provider keys. The backend only reports presence (never the
// key value), so a stored key shows as masked dots.

const keys = reactive<Record<string, string>>({});
const busy = reactive<Record<string, boolean>>({});
const errors = reactive<Record<string, string | undefined>>({});
const setProviders = ref<string[]>([]);
const editing = ref<string | null>(null);
const loaded = ref(false);

// Keys are loaded when the section mounts; the modal re-creates it on every
// open, so the status is always fresh.
onMounted(async () => {
    try {
        const status = await adminApi.listKeys();
        setProviders.value = status.filter((s) => s.set).map((s) => s.provider);
    } catch {
        // A failed status fetch only means the pill can't confirm a key
        // yet; saving a new one still works.
    } finally {
        loaded.value = true;
    }
});

function isSet(provider: string): boolean {
    return setProviders.value.includes(provider);
}

// The pill next to the name carries the provider's status in words, with a
// dot: green when a key is stored, muted when unset.
function statusText(provider: string): string {
    return isSet(provider) ? t("page.keySet") : t("page.keyUnset");
}

function stateClass(provider: string): string {
    return isSet(provider) ? "set" : "unset";
}

function error(provider: string): string | undefined {
    return errors[provider];
}

// --- edit / delete / save ---
function startEdit(provider: string): void {
    keys[provider] = "";
    editing.value = provider;
    errors[provider] = undefined;
}

function cancelEdit(provider: string): void {
    keys[provider] = "";
    // An unset provider keeps its (empty) input row; a set one returns to masked.
    if (isSet(provider)) editing.value = null;
}

async function save(provider: string): Promise<void> {
    busy[provider] = true;
    errors[provider] = undefined;
    try {
        await adminApi.setKey(provider, keys[provider]);
        if (!isSet(provider)) setProviders.value.push(provider);
        keys[provider] = "";
        editing.value = null;
        toastSuccess("settings.saved");
    } catch {
        // The typed value stays in the field for another try
        errors[provider] = t("page.keySaveFailed");
    } finally {
        busy[provider] = false;
    }
}

async function remove(provider: string): Promise<void> {
    busy[provider] = true;
    errors[provider] = undefined;
    try {
        await adminApi.deleteKey(provider);
        setProviders.value = setProviders.value.filter((p) => p !== provider);
    } catch {
        errors[provider] = t("page.keyRemoveFailed");
    } finally {
        busy[provider] = false;
    }
}

// The backend never returns key values, so a stored key renders as dots.
function masked(_provider: string): string {
    return "••••••••";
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

.providers {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    overflow: hidden;

    // The list grows without bound, so rows sit flush against each other with
    // one hairline between: no per-provider card, no per-card margins.
    .provider + .provider {
        border-top: 1px solid var(--border);
    }
}

.provider {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0.7rem 0.85rem;
}

.head {
    display: flex;
    align-items: center;
    gap: 0.5rem;

    .name {
        font-weight: 600;
    }
}

// Status is a pill beside the name: a dot plus its own words, never a
// color alone. Green when a key is stored, muted when unset, red on failure.
.state {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.78rem;
    color: var(--muted);
    padding: 0.05rem 0.45rem;
    border: 1px solid var(--border);
    border-radius: 999px;

    .dot {
        width: 0.4rem;
        height: 0.4rem;
        border-radius: 50%;
        background: currentColor;
    }

    &.set {
        color: var(--ok);
        border-color: color-mix(in srgb, var(--ok) 45%, transparent);
    }

    &.error {
        color: var(--danger);
        border-color: color-mix(in srgb, var(--danger) 45%, transparent);
    }
}

.row {
    display: flex;
    gap: 0.5rem;
    align-items: center;

    .key {
        flex: 1;
        min-width: 0;
        color: var(--muted);
        letter-spacing: 0.08rem;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    input {
        flex: 1;
        min-width: 0;
        background: var(--raised);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.55rem 0.7rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }

        &:disabled {
            opacity: 0.6;
        }
    }
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}
</style>
