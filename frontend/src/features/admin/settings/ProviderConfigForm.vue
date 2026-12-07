<template>
    <div class="provider-form">
        <section v-for="card in state.providers" :key="card.provider" class="card" :class="{ enabled: card.enabled }">
            <header class="card-head">
                <span class="name">{{ providerLabel(card.provider) }}</span>
                <button
                    class="check"
                    :class="{ on: card.enabled }"
                    :aria-pressed="card.enabled"
                    :title="t('settings.enabled')"
                    @click="toggle(card)"
                >
                    ✓
                </button>
            </header>

            <button
                class="retention"
                :class="{ on: card.zero_retention }"
                @click="card.zero_retention = !card.zero_retention"
            >
                <span class="dot" />
                {{ t("settings.noRetention") }}
            </button>

            <template v-if="card.enabled">
                <div class="models">
                    <div class="models-head">
                        <span class="label">{{ t("settings.allowedModels") }}</span>
                        <button
                            class="verify-all"
                            :disabled="verifying[card.provider] || card.models.length === 0"
                            @click="verify(card, card.models)"
                        >
                            {{ verifying[card.provider] ? t("settings.testing") : t("settings.testAll") }}
                        </button>
                    </div>
                    <input v-model="searches[card.provider]" type="search" :placeholder="t('settings.searchModels')" />
                    <div v-if="modelState[card.provider]?.loading" class="hint">
                        {{ t("settings.loadingModels") }}
                    </div>
                    <div v-else-if="modelState[card.provider]?.error" role="alert" class="hint error">
                        {{ t("settings.loadModelsFailed") }}
                    </div>
                    <ul v-else class="model-list">
                        <li v-for="m in filtered(card)" :key="m.id">
                            <label>
                                <input
                                    type="checkbox"
                                    :checked="card.models.includes(m.id)"
                                    @change="toggleModel(card, m.id)"
                                />
                                <span class="model-name">{{ m.name }}</span>
                                <span class="model-id">{{ m.id }}</span>
                                <span v-if="m.pricing" class="model-price">
                                    {{ contextLabel(m.context_length) }} · in ${{ formatPrice(m.pricing.prompt) }} · out
                                    ${{ formatPrice(m.pricing.completion) }}
                                    <template v-if="m.pricing.cache_read !== null">
                                        · cache ${{ formatPrice(m.pricing.cache_read) }}
                                    </template>
                                </span>
                                <span v-else class="model-price free">
                                    {{ contextLabel(m.context_length) }} · {{ t("settings.freeModel") }}
                                </span>
                                <!-- Verification: badge once tested (click to re-run),
                                     test button while untested. -->
                                <button
                                    v-if="card.models.includes(m.id) && verifications[card.provider]?.[m.id]"
                                    class="verify-badge"
                                    :class="badge(verifications[card.provider][m.id]).cls"
                                    :disabled="verifying[card.provider]"
                                    :title="verifications[card.provider][m.id].detail ?? ''"
                                    @click.prevent="verify(card, [m.id])"
                                >
                                    {{ badge(verifications[card.provider][m.id]).label }}
                                </button>
                                <button
                                    v-else-if="card.models.includes(m.id)"
                                    class="verify-badge"
                                    :disabled="verifying[card.provider]"
                                    :title="t('settings.test')"
                                    @click.prevent="verify(card, [m.id])"
                                >
                                    {{ t("settings.test") }}
                                </button>
                            </label>
                        </li>
                        <li v-if="filtered(card).length === 0" class="hint">{{ t("settings.noModelsMatch") }}</li>
                    </ul>
                </div>

                <label class="field">
                    <span>{{ t("settings.defaultModel") }}</span>
                    <select v-model="defaults[card.provider]">
                        <option value="">—</option>
                        <option v-for="id in card.models" :key="id" :value="id">{{ id }}</option>
                    </select>
                </label>
            </template>
        </section>

        <details class="advanced">
            <summary>{{ t("settings.advanced") }}</summary>
            <label class="field">
                <span>{{ t("settings.compactionModel") }}</span>
                <select v-model="state.compaction_model">
                    <option value="">—</option>
                    <option v-for="id in allAllowedModels" :key="id" :value="id">{{ compactionLabel(id) }}</option>
                </select>
                <span class="hint">{{ t("settings.compactionHint") }}</span>
            </label>
        </details>

        <p v-if="error" role="alert" class="hint error">{{ error }}</p>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import { useSettings } from "@/shared/config/settings";
import { PROVIDER_OPTIONS } from "@/features/admin/constants";
import {
    getSettings,
    listModels,
    listVerifications,
    verifyModels,
    type ModelInfoDto,
    type ModelVerificationDto,
    type ProviderSettingsDto,
} from "@/features/admin/api/settings";

// The provider configuration form shared by the welcome flow and the admin
// settings tab. Owns editing state; the caller triggers `submit()` and
// persists the returned snapshot.

export interface ProviderConfigSnapshot {
    providers: ProviderSettingsDto[];
    compaction_model: string | null;
    default: { provider: string; model: string } | null;
}

interface ModelState {
    loading: boolean;
    error: boolean;
    list: ModelInfoDto[];
}

const state = reactive<{ providers: ProviderSettingsDto[]; compaction_model: string | null }>({
    providers: PROVIDER_OPTIONS.map((p) => ({
        provider: p.id,
        enabled: false,
        zero_retention: true,
        models: [],
    })),
    compaction_model: null,
});
const modelState = reactive<Record<string, ModelState>>({});
const searches = reactive<Record<string, string>>({});
// The per-provider chosen default for new conversations.
const defaults = reactive<Record<string, string>>({});
const error = ref("");

// Stored per-model verification results, keyed provider → model, plus the
// per-provider "a test run is in progress" flag.
const verifications = reactive<Record<string, Record<string, ModelVerificationDto>>>({});
const verifying = reactive<Record<string, boolean>>({});

onMounted(async () => {
    try {
        const saved = await getSettings();
        if (saved.providers.length > 0) {
            state.providers = saved.providers;
            state.compaction_model = saved.compaction_model;
            const enabled = saved.providers.filter((p) => p.enabled);
            await Promise.all(enabled.flatMap((p) => [loadModelList(p.provider), loadVerifications(p.provider)]));
            // Restore the instance default chosen earlier (a client-side
            // setting), so the select does not show "—" after reopening.
            const { provider, model } = useSettings();
            if (enabled.some((p) => p.provider === provider.value)) {
                defaults[provider.value] = model.value;
            }
        }
    } catch {
        // First run or server unavailable: the defaults stand.
    }
});

// Fetches the provider's catalog once; repeated calls (re-enabling, remounts
// in the same session) reuse the loaded list.
async function loadModelList(provider: string): Promise<void> {
    if (modelState[provider]) return;
    modelState[provider] = { loading: true, error: false, list: [] };
    try {
        modelState[provider].list = await listModels(provider);
    } catch {
        modelState[provider].error = true;
    } finally {
        modelState[provider].loading = false;
    }
}

async function loadVerifications(provider: string): Promise<void> {
    try {
        const stored = await listVerifications(provider);
        verifications[provider] = Object.fromEntries(stored.map((v) => [v.model, v]));
    } catch {
        // No results yet or fetch failed: rows simply show as untested.
    }
}

// Sends the test request for `models` and merges the results in. The server
// applies the requester's own key and zero-retention preference.
async function verify(card: ProviderSettingsDto, models: string[]): Promise<void> {
    if (models.length === 0 || verifying[card.provider]) return;
    verifying[card.provider] = true;
    error.value = "";
    try {
        const results = await verifyModels(card.provider, models);
        verifications[card.provider] = { ...verifications[card.provider] };
        for (const v of results) verifications[card.provider][v.model] = v;
    } catch {
        error.value = t("settings.testFailed");
    } finally {
        verifying[card.provider] = false;
    }
}

function badge(v: ModelVerificationDto): { cls: string; label: string } {
    if (v.status === "ok") return { cls: "ok", label: "✓" };
    if (v.status === "zdr") return { cls: "zdr", label: t("settings.noZdr") };
    return { cls: "error", label: t("settings.failed") };
}

// True when any verification of this model found no zero-retention endpoints.
function noZdr(id: string): boolean {
    return Object.values(verifications).some((m) => m[id]?.status === "zdr");
}

function compactionLabel(id: string): string {
    return noZdr(id) ? `${id} — ${t("settings.noZdr")}` : id;
}

function providerLabel(id: string): string {
    return PROVIDER_OPTIONS.find((p) => p.id === id)?.label ?? id;
}

async function toggle(card: ProviderSettingsDto): Promise<void> {
    card.enabled = !card.enabled;
    if (card.enabled) void loadModelList(card.provider);
    if (card.enabled && !verifications[card.provider]) void loadVerifications(card.provider);
}

function filtered(card: ProviderSettingsDto): ModelInfoDto[] {
    const query = (searches[card.provider] ?? "").toLowerCase();
    const list = modelState[card.provider]?.list ?? [];
    if (!query) return list;
    return list.filter((m) => m.id.toLowerCase().includes(query) || m.name.toLowerCase().includes(query));
}

// USD per 1M tokens; strip trailing zeros ("0.5" not "0.500").
function formatPrice(value: number | null): string {
    if (value === null) return "—";
    return value.toFixed(value < 0.1 ? 3 : 2).replace(/\.?0+$/, "");
}

// Context window as a compact label ("128K", "1M").
function contextLabel(tokens: number | null): string {
    if (tokens === null) return "";
    if (tokens >= 1_000_000) return `${Math.round(tokens / 1_000_000)}M`;
    return `${Math.round(tokens / 1_000)}K`;
}

function toggleModel(card: ProviderSettingsDto, id: string): void {
    const i = card.models.indexOf(id);
    if (i >= 0) {
        card.models.splice(i, 1);
        if (defaults[card.provider] === id) defaults[card.provider] = "";
        if (state.compaction_model === id) state.compaction_model = null;
    } else {
        card.models.push(id);
    }
}

const allAllowedModels = computed(() => state.providers.flatMap((p) => (p.enabled ? p.models : [])));

// Disabling a provider drops its choice as the default.
function selectedDefault(): { provider: string; model: string } | null {
    for (const p of state.providers) {
        const model = defaults[p.provider];
        if (p.enabled && model) return { provider: p.provider, model };
    }
    return null;
}

/**
 * Validate and hand the current configuration to the caller, which persists
 * it. Returns null (and flags the error) when no default model is chosen.
 */
function submit(): ProviderConfigSnapshot | null {
    const chosen = selectedDefault();
    if (!chosen) {
        error.value = t("settings.defaultRequired");
        return null;
    }
    error.value = "";
    return {
        providers: state.providers,
        compaction_model: state.compaction_model || null,
        default: chosen,
    };
}

defineExpose({ submit });
</script>

<style lang="scss" scoped>
.provider-form {
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
}

.card {
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--raised);
    padding: 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.7rem;

    &.enabled {
        border-color: var(--accent);
    }
}

.card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;

    .name {
        font-size: 1rem;
    }
}

.check {
    width: 1.7rem;
    height: 1.7rem;
    border-radius: 0.4rem;
    border: 1px solid var(--border);
    background: var(--bg);
    color: transparent;
    cursor: pointer;
    font: inherit;
    line-height: 1;

    // Real touch target for the enable toggle
    @media (pointer: coarse) {
        width: 2.5rem;
        height: 2.5rem;
    }

    &.on {
        background: var(--accent);
        border-color: var(--accent);
        color: var(--text);
    }
}

.retention {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    align-self: flex-start;
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.8rem;
    cursor: pointer;
    padding: 0;

    .dot {
        width: 0.5rem;
        height: 0.5rem;
        border-radius: 50%;
        background: var(--border);
    }

    &.on {
        color: var(--text);

        .dot {
            background: var(--accent);
        }
    }
}

.models {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;

    .models-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }

    .label {
        font-size: 0.85rem;
        color: var(--muted);
    }

    .verify-all {
        border: none;
        background: none;
        color: var(--muted);
        font: inherit;
        font-size: 0.8rem;
        cursor: pointer;
        text-decoration: underline;
        padding: 0;

        &:hover:not(:disabled) {
            color: var(--text);
        }

        &:disabled {
            cursor: default;
            opacity: 0.6;
        }
    }

    input[type="search"] {
        background: var(--bg);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.45rem 0.6rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }
    }
}

.model-list {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 14rem;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 0.5rem;

    label {
        display: flex;
        align-items: center;
        gap: 0.5rem;
        padding: 0.4rem 0.6rem;
        cursor: pointer;
        font-size: 0.85rem;

        &:hover {
            background: var(--hover, rgba(255, 255, 255, 0.06));
        }
    }

    .model-name {
        flex: 1;
    }

    .model-id {
        color: var(--muted);
        font-size: 0.75rem;
    }

    .model-price {
        color: var(--muted);
        font-size: 0.75rem;
        white-space: nowrap;

        &.free {
            color: var(--accent);
        }
    }

    // Model rows reflow to two lines instead of overflowing on phones
    @media (max-width: 640px) {
        label {
            flex-wrap: wrap;
            row-gap: 0.2rem;
        }

        .model-name {
            flex: 1 0 100%;
        }
    }

    .verify-badge {
        flex-shrink: 0;
        border: 1px solid var(--border);
        border-radius: 0.4rem;
        background: var(--bg);
        color: var(--muted);
        font: inherit;
        font-size: 0.72rem;
        padding: 0.1rem 0.4rem;
        cursor: pointer;
        white-space: nowrap;

        &:disabled {
            cursor: default;
            opacity: 0.6;
        }

        &.ok {
            color: var(--accent);
            border-color: var(--accent);
        }

        &.zdr,
        &.error {
            color: var(--danger, #e05252);
            border-color: var(--danger, #e05252);
        }
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;

    &.error {
        color: var(--danger, #e05252);
    }
}

.advanced {
    summary {
        cursor: pointer;
        color: var(--muted);
        font-size: 0.85rem;
        margin-bottom: 0.5rem;
    }
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.85rem;
    color: var(--muted);

    select {
        background: var(--raised);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.55rem 0.7rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media (max-width: 639px) {
            font-size: 1rem;
        }
    }
}
</style>
