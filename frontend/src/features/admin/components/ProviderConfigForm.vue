<template>
    <div class="provider-form">
        <div class="summary">
            <span v-for="group in summaryGroups" :key="group.kind" class="summary-chip">
                <span class="kind-dot" :class="`kind-${group.kind}`" aria-hidden="true" />
                <span>{{ t(`providers.kind.${group.kind}`) }}</span>
                <b>{{ providerCountText(group.on, group.total) }}</b>
            </span>
            <span class="summary-chip">
                <span>{{ t("settings.modelsAllowed") }}</span>
                <b>{{ allowedModelsCount }}</b>
            </span>
        </div>

        <section class="provider-group" aria-labelledby="provider-group-chat">
            <header class="provider-group-head">
                <div class="group-title">
                    <span class="kind-dot kind-chat" aria-hidden="true" />
                    <h4 id="provider-group-chat" class="group-name">{{ t("providers.kind.chat") }}</h4>
                </div>
                <span class="group-count">{{ chatCountText }}</span>
            </header>

            <ul class="rows">
                <li v-for="card in state.providers" :key="card.provider" class="row" :class="{ enabled: card.enabled }">
                    <div class="row-head">
                        <button
                            class="row-open"
                            type="button"
                            :disabled="!card.enabled"
                            :aria-expanded="card.enabled && openId === card.provider"
                            @click="openId = openId === card.provider ? null : card.provider"
                        >
                            <svg class="chevron" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M9 6l6 6-6 6" />
                            </svg>
                            <span class="ident">
                                <span class="name-line">
                                    <span class="name">{{ providerLabel(card.provider) }}</span>
                                    <span
                                        v-if="card.provider === 'local' && localOnline !== null"
                                        class="availability"
                                        :class="{ off: !localOnline }"
                                    >
                                        {{ localOnline ? t("settings.online") : t("settings.offline") }}
                                    </span>
                                </span>
                                <span
                                    v-if="providerMeta(card.provider, card.enabled, card.zero_retention)"
                                    class="meta"
                                >
                                    {{ providerMeta(card.provider, card.enabled, card.zero_retention) }}
                                </span>
                            </span>
                        </button>
                        <span v-if="card.enabled" class="models">{{ modelCountText(card.models.length) }}</span>

                        <button
                            class="toggle"
                            role="switch"
                            :aria-checked="card.enabled"
                            :aria-label="t('settings.enabled')"
                            @click="toggle(card)"
                        >
                            <span class="state">{{ card.enabled ? t("settings.on") : t("settings.off") }}</span>
                            <span class="track" aria-hidden="true"><span class="thumb" /></span>
                        </button>
                    </div>

                    <div v-if="card.enabled && openId === card.provider" class="row-body">
                        <p v-if="card.provider === 'local'" class="hint">{{ t("settings.localHelper") }}</p>

                        <section class="group">
                            <div class="group-head">
                                <div class="group-title">
                                    <h3 class="group-label">{{ t("settings.allowedModels") }}</h3>
                                    <span class="group-count">{{ card.models.length }}</span>
                                </div>
                                <button
                                    class="btn btn-secondary btn-sm choose"
                                    type="button"
                                    @click="openPicker(card.provider)"
                                >
                                    {{ t("settings.chooseModels") }}
                                </button>
                            </div>
                            <p v-if="card.models.length === 0" class="hint">{{ t("settings.noModelsChosen") }}</p>
                            <p v-else class="chosen" :title="modelSummary(card)">{{ modelSummary(card) }}</p>

                            <div v-if="card.models.length > 0" class="choices">
                                <label class="field">
                                    <span class="field-label">{{ t("settings.defaultModel") }}</span>
                                    <select :value="defaultFor(card)" @change="setDefaultFor(card, $event)">
                                        <option value="" disabled>{{ t("settings.selectModel") }}</option>
                                        <option v-for="id in card.models" :key="id" :value="id">
                                            {{ modelLabel(card.provider, id) }}
                                        </option>
                                    </select>
                                    <span class="hint">{{ t("settings.defaultModelHint") }}</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">{{ t("settings.taskModel") }}</span>
                                    <select :value="taskFor(card)" @change="setTaskFor(card, $event)">
                                        <option value="">{{ t("settings.noneOption") }}</option>
                                        <option v-for="id in card.models" :key="id" :value="id">
                                            {{ taskOption(card, id) }}
                                        </option>
                                    </select>
                                    <span class="hint">{{ t("settings.taskHint") }}</span>
                                </label>
                            </div>
                        </section>

                        <section class="group">
                            <div class="retention">
                                <button
                                    class="toggle"
                                    role="switch"
                                    :aria-checked="card.zero_retention"
                                    :aria-label="t('settings.noRetention')"
                                    @click="card.zero_retention = !card.zero_retention"
                                >
                                    <span class="track" aria-hidden="true"><span class="thumb" /></span>
                                </button>
                                <div class="retention-copy">
                                    <span class="retention-label">{{ t("settings.noRetention") }}</span>
                                    <span class="hint">{{ t("settings.noRetentionHint") }}</span>
                                </div>
                            </div>
                        </section>
                    </div>
                </li>
            </ul>
        </section>

        <!-- Search is its own kind, so it gets its own group: the admin enables
             the provider and each user supplies the key in their API keys. -->
        <section v-if="searchProvider" class="provider-group" aria-labelledby="provider-group-search">
            <header class="provider-group-head">
                <div class="group-title">
                    <span class="kind-dot kind-search" aria-hidden="true" />
                    <h4 id="provider-group-search" class="group-name">{{ t("providers.kind.search") }}</h4>
                </div>
                <span class="group-count">{{ searchCountText }}</span>
            </header>
            <div class="row search-row">
                <div class="row-head">
                    <span class="ident">
                        <span class="name">{{ searchProvider.label }}</span>
                        <span v-if="providerMeta(searchProvider.id, webSearch.enabled, false)" class="meta">
                            {{ providerMeta(searchProvider.id, webSearch.enabled, false) }}
                        </span>
                    </span>
                    <button
                        class="toggle"
                        role="switch"
                        :aria-checked="webSearch.enabled"
                        :aria-label="t('settings.webSearch')"
                        @click="webSearch.enabled = !webSearch.enabled"
                    >
                        <span class="state">{{ webSearch.enabled ? t("settings.on") : t("settings.off") }}</span>
                        <span class="track" aria-hidden="true"><span class="thumb" /></span>
                    </button>
                </div>
            </div>
        </section>

        <ModelPickerDialog
            :open="pickerCard !== null"
            :provider="pickerCard ? providerLabel(pickerCard.provider) : ''"
            :models="pickerCard ? (modelState[pickerCard.provider]?.list ?? []) : []"
            :loading="pickerCard ? !!modelState[pickerCard.provider]?.loading : false"
            :error="pickerCard ? !!modelState[pickerCard.provider]?.error : false"
            :selected="pickerCard ? pickerCard.models : []"
            :context-windows="pickerCard ? (pickerCard.context_windows ?? {}) : {}"
            :verifications="pickerCard ? (verifications[pickerCard.provider] ?? {}) : {}"
            :verifying="pickerCard ? !!verifying[pickerCard.provider] : false"
            @toggle="onPickerToggle"
            @verify="onPickerVerify"
            @context-change="onContextChange"
            @close="closePicker"
        />

        <StatusNote :message="error || null" />
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { t } from "@/i18n";
import StatusNote from "@/shared/components/StatusNote.vue";
import { PROVIDER_OPTIONS } from "@/features/admin/constants";
import { useLocalAvailability } from "@/shared/composables/useLocalAvailability";
import {
    providerById,
    providerDescription,
    providerLabel,
    SEARCH_PROVIDER_OPTIONS,
    type ProviderKind,
} from "@/shared/config/providers";
import * as adminApi from "@/features/admin/api/admin";
import ModelPickerDialog from "./ModelPickerDialog.vue";
import {
    getSettings,
    listVerifications,
    refreshModels,
    verifyModels,
    type ModelInfoDto,
    type ModelVerificationDto,
    type ProviderSettingsDto,
    type WebSearchSettingsDto,
} from "@/features/admin/api/settings";

// The provider configuration form shared by the welcome flow and the admin
// settings tab. Owns editing state; the caller triggers `submit()` and
// persists the returned snapshot.

export interface ProviderConfigSnapshot {
    // Provider entries with their pre-selected default model embedded.
    providers: ProviderSettingsDto[];
    // Web search on/off; null = off (the stored field is cleared).
    web_search: WebSearchSettingsDto | null;
}

interface ModelState {
    loading: boolean;
    error: boolean;
    list: ModelInfoDto[];
}

function blankCard(provider: string): ProviderSettingsDto {
    return {
        provider,
        enabled: false,
        zero_retention: true,
        models: [],
        context_windows: {},
        task_model: null,
        default_model: null,
    };
}

const state = reactive<{ providers: ProviderSettingsDto[] }>({
    providers: PROVIDER_OPTIONS.map((p) => blankCard(p.id)),
});
// Web search: one registered search provider today; the toggle rides the
// same save as the provider rows. Its label and purpose come from the shared
// provider list so a new search provider shows up here too.
const webSearch = reactive<WebSearchSettingsDto>({ provider: SEARCH_PROVIDER_OPTIONS[0].id, enabled: false });
const searchProvider = SEARCH_PROVIDER_OPTIONS[0];
const modelState = reactive<Record<string, ModelState>>({});
// Which provider's model list is expanded for editing. Null = all collapsed.
const openId = ref<string | null>(null);
// Which provider's model picker dialog is open. Null = closed.
const pickerId = ref<string | null>(null);
const pickerCard = computed(() => state.providers.find((p) => p.provider === pickerId.value) ?? null);
// The per-provider default model for new conversations (client-side state).
const defaults = reactive<Record<string, string>>({});
const error = ref("");
// The admin's own key presence per provider (`GET /providers/keys`), shown
// in each row subtitle as a glance; omitted when the fetch fails.
const keyStatus = reactive<Record<string, boolean>>({});
const keyStatusLoaded = ref(false);

// Stored per-model verification results, keyed provider → model, plus the
// per-provider "a test run is in progress" flag.
const verifications = reactive<Record<string, Record<string, ModelVerificationDto>>>({});
const verifying = reactive<Record<string, boolean>>({});

// The local server (Ollama / LM Studio) goes offline when the operator's
// laptop does: poll its /models while the local provider is enabled and show
// the result as an Online/Offline chip on the row.
const { online: localOnline, startPolling, stopPolling } = useLocalAvailability();
const localEnabled = computed(() => state.providers.find((p) => p.provider === "local")?.enabled);
watch(localEnabled, (enabled) => (enabled ? startPolling() : stopPolling()), { immediate: true });
onUnmounted(stopPolling);

onMounted(async () => {
    void loadKeyStatus();
    try {
        const saved = await getSettings();
        webSearch.provider = saved.web_search?.provider ?? SEARCH_PROVIDER_OPTIONS[0].id;
        webSearch.enabled = saved.web_search?.enabled === true;
        if (saved.providers.length > 0) {
            const cards = saved.providers.map((s) => ({
                ...s,
                context_windows: s.context_windows ?? {},
            }));
            // Stored rows keep their data, in PROVIDER_OPTIONS order; providers
            // added since they saved join as fresh disabled cards.
            state.providers = PROVIDER_OPTIONS.map((p) => cards.find((s) => s.provider === p.id) ?? blankCard(p.id));
            // Stored ids that are no longer in the options stay editable too.
            const extras = cards.filter((s) => !PROVIDER_OPTIONS.some((p) => p.id === s.provider));
            state.providers.push(...extras);
            const enabled = state.providers.filter((p) => p.enabled);
            await Promise.all(enabled.flatMap((p) => [loadModelList(p.provider), loadVerifications(p.provider)]));
            // Restore the pre-selected defaults chosen earlier (server-stored
            // settings), keeping only pairs still allowed by the provider.
            for (const card of enabled) {
                seedContext(card);
                if (card.default_model && card.models.includes(card.default_model)) {
                    defaults[card.provider] = card.default_model;
                }
            }
        }
    } catch {
        // A failure (rate limit, network) means the form shows defaults that
        // may not match what is stored; say so instead of loading silently.
        error.value = t("settings.configLoadFailed");
    } finally {
        // Whatever is on screen now is the state the caller's Save compares
        // against — clean until the admin changes something.
        markSaved();
    }
});

const enabledProviders = computed(() => state.providers.filter((p) => p.enabled));
const enabledCount = computed(() => enabledProviders.value.length);
const allowedModelsCount = computed(() => enabledProviders.value.reduce((n, p) => n + p.models.length, 0));

const summaryGroups = computed<{ kind: ProviderKind; on: number; total: number }[]>(() => [
    { kind: "chat", on: enabledCount.value, total: state.providers.length },
    { kind: "search", on: webSearch.enabled ? 1 : 0, total: SEARCH_PROVIDER_OPTIONS.length },
]);

const chatCountText = computed(() =>
    groupCountText(enabledCount.value, state.providers.length, allowedModelsCount.value),
);

const searchCountText = computed(() => groupCountText(webSearch.enabled ? 1 : 0, SEARCH_PROVIDER_OPTIONS.length, null));

function providerCountText(on: number, total: number): string {
    return t("settings.providerCount").replace("{on}", String(on)).replace("{total}", String(total));
}

function modelCountText(count: number): string {
    return (count === 1 ? t("settings.modelCountOne") : t("settings.modelCount")).replace("{n}", String(count));
}

function groupCountText(on: number, total: number, models: number | null): string {
    const base = t("settings.groupOnCount").replace("{on}", String(on)).replace("{total}", String(total));
    return models === null ? base : `${base} · ${modelCountText(models)}`;
}

// Subtitle: purpose, retention when enabled, and the admin's own key presence.
function providerMeta(id: string, enabled: boolean, zeroRetention: boolean): string {
    const parts: string[] = [];
    const purpose = description(id);
    if (purpose) parts.push(purpose);
    if (enabled && zeroRetention) parts.push(t("settings.metaRetention"));
    if (keyStatusLoaded.value) {
        const set = keyStatus[id] === true;
        if (providerById(id)?.keyOptional) {
            parts.push(set ? t("settings.metaKeySet") : t("settings.metaNoKeyNeeded"));
        } else {
            parts.push(set ? t("settings.metaKeySet") : t("settings.metaNoKey"));
        }
    }
    return parts.join(" · ");
}

async function loadKeyStatus(): Promise<void> {
    try {
        const status = await adminApi.listKeys();
        for (const item of status) keyStatus[item.provider] = item.set;
        keyStatusLoaded.value = true;
    } catch {
        // Presence is a row glance; omit it when the status cannot be loaded.
    }
}

// Fetches the provider's catalog once; repeated calls (re-enabling, remounts
// in the same session) reuse the loaded list. This admin form is the explicit
// refresh action: the backend fetch also seeds published rates for the
// provider's selected models. Read-only polling stays on the public list.
async function loadModelList(provider: string): Promise<void> {
    if (modelState[provider]) return;
    modelState[provider] = { loading: true, error: false, list: [] };
    try {
        modelState[provider].list = await refreshModels(provider);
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
        // A failed fetch is not "untested": say the stored results could not
        // be loaded; the rows show as untested either way.
        error.value = t("settings.verificationsLoadFailed");
    }
}

// Fills in the live context window for selected models that have none saved
// yet; providers that don't publish one (local) stay open for manual entry.
function seedContext(card: ProviderSettingsDto): void {
    const windows = (card.context_windows ??= {});
    for (const id of card.models) {
        if (windows[id] !== undefined) continue;
        const context = modelState[card.provider]?.list.find((m) => m.id === id)?.context_length;
        if (context !== null && context !== undefined) windows[id] = context;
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

function openPicker(provider: string): void {
    pickerId.value = provider;
}

function closePicker(): void {
    pickerId.value = null;
}

function onPickerToggle(id: string): void {
    if (pickerCard.value) toggleModel(pickerCard.value, id);
}

function onPickerVerify(models: string[]): void {
    if (pickerCard.value) void verify(pickerCard.value, models);
}

function onContextChange(id: string, value: number | null): void {
    if (!pickerCard.value) return;
    const windows = (pickerCard.value.context_windows ??= {});
    if (value === null) delete windows[id];
    else windows[id] = value;
}

function modelLabel(provider: string, id: string): string {
    return modelState[provider]?.list.find((m) => m.id === id)?.name ?? id;
}

function modelSummary(card: ProviderSettingsDto): string {
    return card.models.map((id) => modelLabel(card.provider, id)).join(", ");
}

function taskOption(card: ProviderSettingsDto, id: string): string {
    const label = modelLabel(card.provider, id);
    return verifications[card.provider]?.[id]?.status === "zdr" ? `${label} — ${t("settings.noZdr")}` : label;
}

function description(id: string): string {
    const key = providerDescription(id);
    return key ? t(key) : "";
}

async function toggle(card: ProviderSettingsDto): Promise<void> {
    card.enabled = !card.enabled;
    if (card.enabled) {
        void loadModelList(card.provider).then(() => seedContext(card));
        if (!verifications[card.provider]) void loadVerifications(card.provider);
        openId.value = card.provider;
    }
}

// Select values: unset (undefined/null) reads as "—", not a blank control.
function defaultFor(card: ProviderSettingsDto): string {
    return defaults[card.provider] ?? "";
}

function setDefaultFor(card: ProviderSettingsDto, event: Event): void {
    defaults[card.provider] = (event.target as HTMLSelectElement).value;
}

function taskFor(card: ProviderSettingsDto): string {
    return card.task_model ?? "";
}

function setTaskFor(card: ProviderSettingsDto, event: Event): void {
    card.task_model = (event.target as HTMLSelectElement).value || null;
}

function toggleModel(card: ProviderSettingsDto, id: string): void {
    const windows = (card.context_windows ??= {});
    const i = card.models.indexOf(id);
    if (i >= 0) {
        card.models.splice(i, 1);
        delete windows[id];
        if (defaults[card.provider] === id) defaults[card.provider] = "";
        if (card.task_model === id) card.task_model = null;
    } else {
        card.models.push(id);
        seedContext(card);
    }
}

// The provider entry as it is sent to the server: sorted context windows,
// only for models still selected.
function cardSnapshot(card: ProviderSettingsDto): ProviderSettingsDto {
    const windows = Object.fromEntries(
        Object.entries(card.context_windows ?? {})
            .filter(([id]) => card.models.includes(id))
            .sort(([a], [b]) => a.localeCompare(b)),
    );
    return { ...card, context_windows: windows, default_model: defaults[card.provider] || null };
}

/**
 * Validate and hand the current configuration to the caller, which persists
 * it. Returns null (and flags the error) when an enabled provider has no
 * default model.
 */
function submit(): ProviderConfigSnapshot | null {
    const missing = state.providers.find((p) => p.enabled && !defaults[p.provider]);
    if (missing) {
        error.value = `${t("settings.defaultRequired")} (${providerLabel(missing.provider)})`;
        return null;
    }
    error.value = "";
    return {
        providers: state.providers.map(cardSnapshot),
        web_search: webSearch.enabled ? { provider: webSearch.provider, enabled: true } : null,
    };
}

// --- Dirty tracking ---
//
// The editing state is only form-local until the caller saves. The baseline
// is the snapshot as last persisted (set on load and after a successful
// save); anything differing from it makes the caller's Save button show
// "Save changes".

const baseline = ref<string | null>(null);

function snapshotJson(): string {
    return JSON.stringify({
        providers: state.providers
            .map(cardSnapshot)
            // Model order is not semantic; sorting keeps an unchanged set clean.
            .map((p) => ({ ...p, models: [...p.models].sort() })),
        web_search: webSearch.enabled ? webSearch.provider : null,
    });
}

const dirty = computed(() => baseline.value !== null && snapshotJson() !== baseline.value);

function markSaved(): void {
    baseline.value = snapshotJson();
}

defineExpose({ submit, dirty, markSaved });
</script>

<style lang="scss" scoped>
.provider-form {
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
}

.summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0.2rem 0 0;

    .summary-chip {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        padding: 0.3rem 0.65rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        background: var(--bg);
        color: var(--muted);
        font-size: 0.78rem;
        white-space: nowrap;

        b {
            color: var(--text);
            font-weight: 600;
            font-variant-numeric: tabular-nums;
        }
    }
}

.rows {
    list-style: none;
    margin: 0;
    padding: 0;

    .row {
        border-bottom: 1px solid var(--border);

        &:last-child {
            border-bottom: none;
        }

        &.enabled .name {
            color: var(--text);
        }
    }
}

.provider-group {
    display: flex;
    flex-direction: column;
    // 0.4rem plus the form's 0.8rem gap = 1.2rem between blocks.
    margin-top: 0.4rem;
}

.provider-group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding-bottom: 0.45rem;
    border-bottom: 1px solid var(--border);

    .group-title {
        display: flex;
        align-items: center;
        gap: 0.5rem;
        min-width: 0;
    }

    .group-name {
        margin: 0;
        font-size: 0.7rem;
        font-weight: 600;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text);
    }
}

.row-head {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.65rem 0.2rem;

    .ident {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 0.15rem;
    }

    .name-line {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 0.35rem 0.55rem;
        min-width: 0;
    }

    .name {
        color: var(--muted);
        font-size: 0.95rem;
        font-weight: 600;
        overflow-wrap: anywhere;
    }

    .meta {
        color: var(--muted);
        font-size: 0.8rem;
        line-height: 1.45;
        overflow-wrap: anywhere;
    }

    .models {
        color: var(--muted);
        font-size: 0.8rem;
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
    }

    // Online/Offline chip for the local provider's reachability check.
    .availability {
        display: inline-flex;
        align-items: center;
        gap: 0.3rem;
        flex-shrink: 0;
        border: 1px solid var(--ok);
        border-radius: 0.4rem;
        color: var(--ok);
        font-size: 0.72rem;
        padding: 0.1rem 0.4rem;

        &.off {
            color: var(--danger);
            border-color: var(--danger);
        }
    }
}

.search-row .name {
    color: var(--text);
}

// On/off switch: the state is text next to the track, never color alone.
.toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    border: none;
    background: none;
    padding: 0;
    cursor: pointer;
    font: inherit;
    font-size: 0.8rem;
    color: var(--muted);
    flex-shrink: 0;

    .track {
        position: relative;
        width: 2.2rem;
        height: 1.25rem;
        border-radius: 999px;
        background: var(--bg);
        border: 1px solid var(--border);
        transition:
            background 0.15s ease-out,
            border-color 0.15s ease-out;
    }

    .thumb {
        position: absolute;
        top: 2px;
        left: 2px;
        width: 0.85rem;
        height: 0.85rem;
        border-radius: 50%;
        background: var(--muted);
        transition:
            transform 0.15s ease-out,
            background 0.15s ease-out;
    }

    &[aria-checked="true"] {
        color: var(--text);

        .track {
            background: var(--accent);
            border-color: var(--accent);
        }

        .thumb {
            transform: translateX(0.95rem);
            background: var(--text);
        }
    }

    // Larger touch target with the pointer cursor
    @media (pointer: coarse) {
        .track {
            width: 2.75rem;
            height: 1.55rem;
        }

        .thumb {
            width: 1.15rem;
            height: 1.15rem;
            top: 3px;
        }

        &[aria-checked="true"] .thumb {
            transform: translateX(1.2rem);
        }
    }
}

.row-open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: flex-start;
    gap: 0.55rem;
    border: none;
    background: none;
    padding: 0.3rem 0.4rem;
    margin-left: -0.4rem;
    border-radius: 0.4rem;
    font: inherit;
    text-align: left;
    cursor: pointer;

    &:hover:not(:disabled) {
        background: var(--hover);
    }

    &:disabled {
        cursor: default;
    }

    .chevron {
        width: 0.9rem;
        height: 0.9rem;
        margin-top: 0.35rem;
        flex-shrink: 0;
        fill: none;
        stroke: var(--muted);
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
        transition: transform 0.15s ease-out;
    }

    &:disabled .chevron {
        opacity: 0.45;
    }

    &[aria-expanded="true"] .chevron {
        transform: rotate(90deg);
    }
}

.row-body {
    display: flex;
    flex-direction: column;
    margin: 0 0.2rem 0.9rem;
    padding: 0.65rem 0 0.1rem 1rem;
    border-left: 1px solid color-mix(in oklab, var(--border) 75%, transparent);
}

.group {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding-bottom: 0.9rem;

    & + .group {
        padding-top: 0.9rem;
        border-top: 1px solid color-mix(in oklab, var(--border) 60%, transparent);
    }

    &:last-child {
        padding-bottom: 0;
    }
}

.group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
}

.group-title {
    display: flex;
    align-items: baseline;
    gap: 0.4rem;
    min-width: 0;
}

.group-label {
    margin: 0;
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--text);
}

.group-count {
    color: var(--muted);
    font-size: 0.78rem;
    font-variant-numeric: tabular-nums;
}

.choose {
    flex-shrink: 0;
}

.chosen {
    color: var(--muted);
    font-size: 0.8rem;
    line-height: 1.45;
    margin: 0;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    overflow-wrap: anywhere;
}

// Retention preference as a labeled switch with a helper line.
.retention {
    display: flex;
    align-items: flex-start;
    gap: 0.7rem;

    .toggle {
        margin-top: 0.1rem;

        // No state text beside this one; the label column carries the name.
        .state {
            display: none;
        }
    }

    .retention-copy {
        display: flex;
        flex-direction: column;
        gap: 0.15rem;
    }

    .retention-label {
        font-size: 0.85rem;
        color: var(--text);
    }
}

// Per-provider default and compacting model, side by side on wide screens.
.choices {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.8rem;
    margin-top: 0.15rem;

    @media all and (max-width: variables.$s) {
        grid-template-columns: 1fr;
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    min-width: 0;

    .field-label {
        color: var(--muted);
        font-size: 0.8rem;
    }

    select {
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

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }

    .hint {
        font-size: 0.75rem;
    }
}
</style>
