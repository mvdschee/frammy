<template>
    <div class="provider-form">
        <p class="summary" :class="{ empty: enabledCount === 0 }">{{ summary }}</p>

        <ul class="rows">
            <li v-for="card in state.providers" :key="card.provider" class="row" :class="{ enabled: card.enabled }">
                <div class="row-head">
                    <button
                        class="toggle"
                        role="switch"
                        :aria-checked="card.enabled"
                        :aria-label="t('settings.enabled')"
                        @click="toggle(card)"
                    >
                        <span class="track" aria-hidden="true"><span class="thumb" /></span>
                        <span class="state">{{ card.enabled ? t("settings.on") : t("settings.off") }}</span>
                    </button>
                    <button
                        v-if="card.enabled"
                        class="row-open"
                        :aria-expanded="openId === card.provider"
                        @click="openId = openId === card.provider ? null : card.provider"
                    >
                        <span class="name">{{ providerLabel(card.provider) }}</span>
                        <span
                            v-if="card.provider === 'local' && localOnline !== null"
                            class="availability"
                            :class="{ off: !localOnline }"
                        >
                            {{ localOnline ? t("settings.online") : t("settings.offline") }}
                        </span>
                        <span class="meta">{{ rowMeta(card) }}</span>
                        <svg class="chevron" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M9 6l6 6-6 6" />
                        </svg>
                    </button>
                    <span v-else class="name">{{ providerLabel(card.provider) }}</span>
                </div>

                <div v-if="card.enabled && openId === card.provider" class="row-body">
                    <p v-if="card.provider === 'local'" class="hint">{{ t("settings.localHelper") }}</p>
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

                    <div class="models">
                        <div class="models-head">
                            <span class="label"> {{ t("settings.allowedModels") }} ({{ card.models.length }}) </span>
                            <button
                                class="verify-all"
                                :disabled="verifying[card.provider] || card.models.length === 0"
                                @click="verify(card, card.models)"
                            >
                                {{ verifying[card.provider] ? t("settings.testing") : t("settings.testAll") }}
                            </button>
                        </div>
                        <p class="hint">{{ t("settings.testHint") }}</p>
                        <input
                            v-model="searches[card.provider]"
                            type="search"
                            :placeholder="t('settings.searchModels')"
                        />
                        <div v-if="modelState[card.provider]?.loading" class="hint">
                            {{ t("settings.loadingModels") }}
                        </div>
                        <StatusNote
                            v-else-if="modelState[card.provider]?.error"
                            :message="t('settings.loadModelsFailed')"
                        />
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
                                        {{ contextLabel(m.context_length) }} · in ${{ formatPrice(m.pricing.prompt) }} ·
                                        out ${{ formatPrice(m.pricing.completion) }}
                                        <template v-if="m.pricing.cache_read !== null">
                                            · cache ${{ formatPrice(m.pricing.cache_read) }}
                                        </template>
                                    </span>
                                    <span v-else class="model-price" :class="{ free: m.id.endsWith(':free') }">
                                        {{ contextLabel(m.context_length)
                                        }}<template v-if="m.id.endsWith(':free')">
                                            · {{ t("settings.freeModel") }}</template
                                        >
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

                    <div class="choices">
                        <label class="field">
                            <span>{{ t("settings.defaultModel") }}</span>
                            <select :value="defaultFor(card)" @change="setDefaultFor(card, $event)">
                                <option value="">—</option>
                                <option v-for="id in card.models" :key="id" :value="id">{{ id }}</option>
                            </select>
                            <span class="hint">{{ t("settings.defaultModelHint") }}</span>
                        </label>

                        <label class="field">
                            <span>{{ t("settings.compactionModel") }}</span>
                            <select :value="compactionFor(card)" @change="setCompactionFor(card, $event)">
                                <option value="">—</option>
                                <option v-for="id in card.models" :key="id" :value="id">
                                    {{ compactionLabel(id) }}
                                </option>
                            </select>
                            <span class="hint">{{ t("settings.compactionHint") }}</span>
                        </label>
                    </div>
                </div>
            </li>
        </ul>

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
    // Provider entries with their pre-selected default model embedded.
    providers: ProviderSettingsDto[];
}

interface ModelState {
    loading: boolean;
    error: boolean;
    list: ModelInfoDto[];
}

const state = reactive<{ providers: ProviderSettingsDto[] }>({
    providers: PROVIDER_OPTIONS.map((p) => ({
        provider: p.id,
        enabled: false,
        zero_retention: true,
        models: [],
        compaction_model: null,
        default_model: null,
    })),
});
const modelState = reactive<Record<string, ModelState>>({});
const searches = reactive<Record<string, string>>({});
// Which provider's model list is expanded for editing. Null = all collapsed.
const openId = ref<string | null>(null);
// The per-provider default model for new conversations (client-side state).
const defaults = reactive<Record<string, string>>({});
const error = ref("");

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
    try {
        const saved = await getSettings();
        if (saved.providers.length > 0) {
            // Stored rows keep their data, in PROVIDER_OPTIONS order; providers
            // added since they saved join as fresh disabled cards.
            state.providers = PROVIDER_OPTIONS.map((p) => {
                const existing = saved.providers.find((s) => s.provider === p.id);
                return (
                    existing ?? {
                        provider: p.id,
                        enabled: false,
                        zero_retention: true,
                        models: [],
                        compaction_model: null,
                        default_model: null,
                    }
                );
            });
            // Stored ids that are no longer in the options stay editable too.
            const extras = saved.providers.filter((s) => !PROVIDER_OPTIONS.some((p) => p.id === s.provider));
            state.providers.push(...extras);
            const enabled = saved.providers.filter((p) => p.enabled);
            await Promise.all(enabled.flatMap((p) => [loadModelList(p.provider), loadVerifications(p.provider)]));
            // Restore the pre-selected defaults chosen earlier (server-stored
            // settings), keeping only pairs still allowed by the provider.
            for (const card of enabled) {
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

const summary = computed(() => {
    if (enabledCount.value === 0) return t("settings.noneEnabled");
    const models = enabledProviders.value.reduce((n, p) => n + p.models.length, 0);
    return `${enabledCount.value} / ${state.providers.length} ${t("settings.providersEnabled")} · ${models} ${t("settings.modelsAllowed")}`;
});

function rowMeta(card: ProviderSettingsDto): string {
    const parts = [`${card.models.length} ${t("settings.modelsAllowed")}`];
    if (card.zero_retention) parts.push(t("settings.noRetention"));
    return parts.join(" · ");
}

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
        // A failed fetch is not "untested": say the stored results could not
        // be loaded; the rows show as untested either way.
        error.value = t("settings.verificationsLoadFailed");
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
    if (v.status === "ok") return { cls: "ok", label: t("settings.works") };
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
    if (card.enabled) {
        void loadModelList(card.provider);
        if (!verifications[card.provider]) void loadVerifications(card.provider);
        openId.value = card.provider;
    }
}

function filtered(card: ProviderSettingsDto): ModelInfoDto[] {
    const query = (searches[card.provider] ?? "").toLowerCase();
    const list = modelState[card.provider]?.list ?? [];
    const matches = query
        ? list.filter((m) => m.id.toLowerCase().includes(query) || m.name.toLowerCase().includes(query))
        : [...list];
    // Selected models lead so the current choice is visible without scrolling.
    return matches.sort((a, b) => {
        const sa = card.models.includes(a.id) ? 0 : 1;
        const sb = card.models.includes(b.id) ? 0 : 1;
        return sa - sb;
    });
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

// Select values: unset (undefined/null) reads as "—", not a blank control.
function defaultFor(card: ProviderSettingsDto): string {
    return defaults[card.provider] ?? "";
}

function setDefaultFor(card: ProviderSettingsDto, event: Event): void {
    defaults[card.provider] = (event.target as HTMLSelectElement).value;
}

function compactionFor(card: ProviderSettingsDto): string {
    return card.compaction_model ?? "";
}

function setCompactionFor(card: ProviderSettingsDto, event: Event): void {
    card.compaction_model = (event.target as HTMLSelectElement).value || null;
}

function toggleModel(card: ProviderSettingsDto, id: string): void {
    const i = card.models.indexOf(id);
    if (i >= 0) {
        card.models.splice(i, 1);
        if (defaults[card.provider] === id) defaults[card.provider] = "";
        if (card.compaction_model === id) card.compaction_model = null;
    } else {
        card.models.push(id);
    }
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
        providers: state.providers.map((p) => ({ ...p, default_model: defaults[p.provider] || null })),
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
    return JSON.stringify(
        state.providers
            .map((p) => ({ ...p, default_model: defaults[p.provider] || null }))
            // Model order is not semantic; sorting keeps an unchanged set clean.
            .map((p) => ({ ...p, models: [...p.models].sort() })),
    );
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
    font-size: 0.8rem;
    color: var(--muted);
    margin: 0;

    &.empty {
        color: var(--text);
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

.row-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.5rem 0.2rem;

    > .name {
        color: var(--muted);
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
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
    align-items: baseline;
    gap: 0.7rem;
    border: none;
    background: none;
    padding: 0.35rem 0.4rem;
    border-radius: 0.4rem;
    font: inherit;
    text-align: left;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }

    .name {
        color: var(--text);
    }

    .meta {
        flex: 1;
        min-width: 0;
        color: var(--muted);
        font-size: 0.8rem;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .chevron {
        align-self: center;
        width: 0.9rem;
        height: 0.9rem;
        flex-shrink: 0;
        fill: none;
        stroke: var(--muted);
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
        transition: transform 0.15s ease-out;

        [aria-expanded="true"] & {
            transform: rotate(90deg);
        }
    }

    // Meta drops under the name on narrow screens
    @media all and (max-width: variables.$s) {
        flex-wrap: wrap;
        row-gap: 0.1rem;

        .name {
            flex: 1;
            min-width: 0;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }

        .meta {
            flex: 1 0 100%;
        }

        .chevron {
            order: 3;
        }
    }
}

.row-body {
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
    padding: 0.2rem 0.2rem 0.9rem;
}

// Retention preference as a labeled switch with a helper line.
.retention {
    display: flex;
    align-items: flex-start;
    gap: 0.7rem;

    .toggle {
        margin-top: 0.15rem;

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

        // Small accent text on dark: the light ramp end, --accent itself is
        // below contrast for body-size text here.
        &.free {
            color: var(--hz-2);
        }
    }

    // Model rows reflow to two lines instead of overflowing on phones
    @media all and (max-width: variables.$s) {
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
            color: var(--ok);
            border-color: var(--ok);
        }

        &.zdr,
        &.error {
            color: var(--danger);
            border-color: var(--danger);
        }
    }
}

// Per-provider default and compacting model, side by side on wide screens.
.choices {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.8rem;

    @media all and (max-width: variables.$s) {
        grid-template-columns: 1fr;
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.85rem;
    color: var(--muted);

    select {
        background: var(--bg);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.55rem 0.7rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }
}
</style>
