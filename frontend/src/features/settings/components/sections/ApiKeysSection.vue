<template>
    <div class="api-keys">
        <h3 class="block-title">{{ t("settings.apiKeys") }}</h3>
        <p class="intro">{{ t("page.settingsIntro") }}</p>

        <template v-if="loaded">
            <!-- One row per provider; entering a key is a mode of the row, so
                 the default view stays a scannable list of names and states. -->
            <section class="providers">
                <div v-for="option in keyProviders" :key="option.id" class="provider">
                    <div class="head">
                        <span class="ident">
                            <span class="name">{{ option.label }}</span>
                            <span class="state" :class="stateClass(option.id)">
                                <span class="dot" aria-hidden="true" />
                                {{ statusText(option.id) }}
                            </span>
                        </span>

                        <span v-if="editing !== option.id" class="actions">
                            <template v-if="isSet(option.id)">
                                <span class="key mono">{{ masked(option.id) }}</span>
                                <button class="btn btn-secondary" @click="startEdit(option.id)">
                                    {{ t("page.editKey") }}
                                </button>
                                <button class="btn btn-tertiary" :disabled="busy[option.id]" @click="remove(option.id)">
                                    {{ t("page.removeKey") }}
                                </button>
                            </template>
                            <button v-else class="btn btn-secondary" @click="startEdit(option.id)">
                                {{ t("page.addKey") }}
                            </button>
                        </span>
                    </div>

                    <div v-if="editing === option.id" class="editor">
                        <input
                            :ref="(el) => setInputRef(option.id, el)"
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
                            {{ busy[option.id] ? t("page.saving") : t("page.saveKey") }}
                        </button>
                        <button class="btn btn-tertiary" :disabled="busy[option.id]" @click="cancelEdit(option.id)">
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
import { nextTick, onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import { toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import * as adminApi from "@/features/admin/api/admin";
import { PROVIDER_OPTIONS, SEARCH_PROVIDER_OPTIONS } from "@/shared/config/providers";

// Per-account provider keys. The backend only reports presence (never the
// key value), so a stored key shows as masked dots. Search providers (web
// search) appear here too: their key is user-supplied, like every other.
const keyProviders = [...PROVIDER_OPTIONS, ...SEARCH_PROVIDER_OPTIONS];

const keys = reactive<Record<string, string>>({});
const busy = reactive<Record<string, boolean>>({});
const errors = reactive<Record<string, string | undefined>>({});
const setProviders = ref<string[]>([]);
const editing = ref<string | null>(null);
const loaded = ref(false);
const inputs = reactive<Record<string, HTMLInputElement | null>>({});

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

// The inline state next to the name carries the provider's status in words,
// with a dot: green when a key is stored, muted when unset.
function statusText(provider: string): string {
    return isSet(provider) ? t("page.keySet") : t("page.keyUnset");
}

function stateClass(provider: string): string {
    return isSet(provider) ? "set" : "unset";
}

function setInputRef(provider: string, el: unknown): void {
    inputs[provider] = el instanceof HTMLInputElement ? el : null;
}

function error(provider: string): string | undefined {
    return errors[provider];
}

// --- edit / delete / save ---
function startEdit(provider: string): void {
    keys[provider] = "";
    editing.value = provider;
    errors[provider] = undefined;
    void nextTick(() => inputs[provider]?.focus());
}

function cancelEdit(provider: string): void {
    keys[provider] = "";
    editing.value = null;
    errors[provider] = undefined;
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
    gap: 0.5rem;
    padding: 0.75rem 1rem;

    :deep(.status-note) {
        margin: 0;
    }
}

.head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.5rem 0.75rem;

    .ident {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 0.35rem 0.55rem;
        min-width: 0;
    }

    .name {
        font-size: 0.95rem;
        font-weight: 600;
        overflow-wrap: anywhere;
    }
}

// Status sits beside the name: a dot plus its own words, never color alone.
// Green when a key is stored, muted when unset.
.state {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.78rem;
    color: var(--muted);

    .dot {
        width: 0.4rem;
        height: 0.4rem;
        border-radius: 50%;
        background: currentColor;
    }

    &.set {
        color: var(--ok);
    }
}

.actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 0.5rem;

    .key {
        color: var(--muted);
        font-family: var(--font-mono);
        letter-spacing: 0.08rem;
        margin-right: 0.15rem;
    }
}

.editor {
    display: flex;
    align-items: center;
    gap: 0.5rem;

    input {
        flex: 1;
        min-width: 0;
        background: var(--bg);
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        color: var(--text);
        padding: 0.5rem 0.65rem;
        font: inherit;
        font-size: 0.85rem;
        outline: none;
        transition:
            border-color 0.15s ease-out,
            box-shadow 0.15s ease-out;

        &:focus {
            border-color: var(--accent);
            box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 28%, transparent);
        }

        &:disabled {
            opacity: 0.6;
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }
}

@media all and (max-width: variables.$s) {
    .actions {
        width: 100%;
        justify-content: flex-start;
    }

    .editor {
        flex-wrap: wrap;

        input {
            flex: 1 0 100%;
        }
    }
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}
</style>
