<template>
    <main class="welcome-page">
        <div class="col">
            <h1 class="title"><span class="glyph">⌾</span>{{ t("welcome.title") }}</h1>
            <p class="intro">{{ t("welcome.intro") }}</p>

            <div class="cards">
                <section
                    v-for="card in state.providers"
                    :key="card.provider"
                    class="card"
                    :class="{ enabled: card.enabled }"
                >
                    <header class="card-head">
                        <span class="name">{{ providerLabel(card.provider) }}</span>
                        <button
                            class="check"
                            :class="{ on: card.enabled }"
                            :aria-pressed="card.enabled"
                            :title="t('welcome.enabled')"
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
                        {{ t("welcome.noRetention") }}
                    </button>

                    <template v-if="card.enabled">
                        <div class="models">
                            <span class="label">{{ t("welcome.allowedModels") }}</span>
                            <input
                                v-model="searches[card.provider]"
                                type="search"
                                :placeholder="t('welcome.searchModels')"
                            />
                            <div v-if="modelState[card.provider]?.loading" class="hint">
                                {{ t("welcome.loadingModels") }}
                            </div>
                            <div v-else-if="modelState[card.provider]?.error" class="hint error">
                                {{ t("welcome.loadModelsFailed") }}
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
                                            {{ contextLabel(m.context_length) }} · in ${{
                                                formatPrice(m.pricing.prompt)
                                            }}
                                            · out ${{ formatPrice(m.pricing.completion) }}
                                            <template v-if="m.pricing.cache_read !== null">
                                                · cache ${{ formatPrice(m.pricing.cache_read) }}
                                            </template>
                                        </span>
                                        <span v-else class="model-price free">
                                            {{ contextLabel(m.context_length) }} ·
                                            {{ t("welcome.freeModel") }}
                                        </span>
                                    </label>
                                </li>
                                <li v-if="filtered(card).length === 0" class="hint">
                                    {{ t("welcome.noModelsMatch") }}
                                </li>
                            </ul>
                        </div>

                        <label class="field">
                            <span>{{ t("welcome.defaultModel") }}</span>
                            <select v-model="defaults[card.provider]">
                                <option value="">—</option>
                                <option v-for="id in card.models" :key="id" :value="id">{{ id }}</option>
                            </select>
                        </label>
                    </template>
                </section>
            </div>

            <details class="advanced">
                <summary>{{ t("welcome.advanced") }}</summary>
                <label class="field">
                    <span>{{ t("welcome.compactionModel") }}</span>
                    <select v-model="state.compaction_model">
                        <option value="">—</option>
                        <option v-for="id in allAllowedModels" :key="id" :value="id">
                            {{ id }}
                        </option>
                    </select>
                    <span class="hint">{{ t("welcome.compactionHint") }}</span>
                </label>
            </details>

            <p class="note">{{ t("welcome.keyNote") }}</p>
            <p v-if="stateError" class="note error">{{ stateError }}</p>

            <div class="actions">
                <button class="ghost" @click="skip">{{ t("welcome.skip") }}</button>
                <button class="primary" :disabled="!canEnter || saving" @click="enter">
                    {{ t("welcome.enter") }}
                </button>
            </div>
        </div>
    </main>
</template>

<script lang="ts" setup>
import { computed, reactive, ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { dismissWelcome } from "@/app/router";
import { useSettings } from "@/shared/config/settings";
import { PROVIDER_OPTIONS } from "../constants";
import { getSettings, listModels, updateSettings, type ModelInfoDto, type ProviderSettingsDto } from "../api/settings";

const { effort, setModelSettings } = useSettings();
const router = useRouter();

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
// The per-provider chosen default for new conversations (localStorage-backed).
const defaults = reactive<Record<string, string>>({});
const stateError = ref("");
const saving = ref(false);

// Load the saved configuration; an empty server response falls back to the
// defaults above (first run, before the tables have rows for this user).
void (async () => {
    try {
        const saved = await getSettings();
        if (saved.providers.length > 0) {
            state.providers = saved.providers;
            state.compaction_model = saved.compaction_model;
        }
    } catch {
        // First run or server unavailable: the defaults stand.
    }
})();

function providerLabel(id: string): string {
    return PROVIDER_OPTIONS.find((p) => p.id === id)?.label ?? id;
}

async function toggle(card: ProviderSettingsDto): Promise<void> {
    card.enabled = !card.enabled;
    if (card.enabled && !modelState[card.provider]) {
        modelState[card.provider] = { loading: true, error: false, list: [] };
        try {
            modelState[card.provider].list = await listModels(card.provider);
        } catch {
            modelState[card.provider].error = true;
        } finally {
            modelState[card.provider].loading = false;
        }
    }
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

const canEnter = computed(() => selectedDefault() !== null);

// Disabling a provider drops its choice as the default.
function selectedDefault(): { provider: string; model: string } | null {
    for (const p of state.providers) {
        const model = defaults[p.provider];
        if (p.enabled && model) return { provider: p.provider, model };
    }
    return null;
}

async function enter(): Promise<void> {
    const chosen = selectedDefault();
    if (!chosen) return;
    saving.value = true;
    stateError.value = "";
    try {
        await updateSettings({
            providers: state.providers,
            compaction_model: state.compaction_model || null,
        });
        setModelSettings({ ...chosen, effort: effort.value });
        dismissWelcome();
        void router.push("/");
    } catch {
        stateError.value = t("welcome.saveFailed");
    } finally {
        saving.value = false;
    }
}

function skip(): void {
    dismissWelcome();
    void router.push("/");
}
</script>

<style lang="scss" scoped>
.welcome-page {
    min-height: 100vh;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 2rem 1rem;
}

.col {
    width: 40rem;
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

.cards {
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

    .label {
        font-size: 0.85rem;
        color: var(--muted);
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
    }
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;

    &.error {
        color: var(--danger, #e05252);
    }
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
