<template>
    <div class="pricing">
        <h4 class="pricing-title">{{ t("settings.pricing") }}</h4>
        <p class="hint">{{ t("settings.pricingHint") }}</p>

        <StatusNote :message="loadError ? t('settings.pricingLoadFailed') : null" />
        <p v-if="loading" class="hint">{{ t("page.loading") }}</p>
        <template v-else>
            <ul v-if="entries.length > 0" class="pricing-list">
                <li v-for="entry in entries" :key="`${entry.provider}/${entry.model}`" class="pricing-row">
                    <div class="row-head">
                        <span class="provider">{{ providerLabel(entry.provider) }}</span>
                        <span class="model">{{ entry.model }}</span>
                        <span class="source" :class="{ manual: entry.manual }">
                            {{ entry.manual ? t("settings.pricingManual") : t("settings.pricingSeeded") }}
                        </span>
                    </div>
                    <div class="row-body">
                        <span class="rate"> {{ t("settings.priceInput") }} <b>{{ rateLabel(entry.prompt) }}</b> </span>
                        <span class="rate">
                            {{ t("settings.priceOutput") }} <b>{{ rateLabel(entry.completion) }}</b>
                        </span>
                        <span class="rate">
                            {{ t("settings.priceCacheRead") }} <b>{{ rateLabel(entry.cache_read) }}</b>
                        </span>
                        <span class="rate">
                            {{ t("settings.priceCacheWrite") }} <b>{{ rateLabel(entry.cache_write) }}</b>
                        </span>
                        <span class="row-actions">
                            <button class="btn btn-tertiary btn-sm" @click="edit(entry)">
                                {{ t("page.editKey") }}
                            </button>
                            <button class="btn btn-tertiary btn-sm" :disabled="busy" @click="remove(entry)">
                                {{ t("settings.pricingDelete") }}
                            </button>
                        </span>
                    </div>
                </li>
            </ul>
            <p v-else class="hint">{{ t("settings.pricingEmpty") }}</p>

            <form class="pricing-form" @submit.prevent="save">
                <div class="form-grid">
                    <label class="field">
                        <span class="field-label">{{ t("settings.provider") }}</span>
                        <select v-model="form.provider" :disabled="editing !== null">
                            <option v-for="option in PROVIDER_OPTIONS" :key="option.id" :value="option.id">
                                {{ option.label }}
                            </option>
                        </select>
                    </label>
                    <label class="field">
                        <span class="field-label">{{ t("settings.model") }}</span>
                        <select
                            v-model="form.model"
                            :disabled="editing !== null || modelsLoading || modelOptions.length === 0"
                        >
                            <option value="" disabled>{{ t("settings.selectModel") }}</option>
                            <option v-for="option in modelOptions" :key="option.id" :value="option.id">
                                {{ option.label }}
                            </option>
                        </select>
                        <span v-if="modelsLoading" class="hint">{{ t("settings.loadingModels") }}</span>
                        <StatusNote v-else-if="modelsError" :message="t('settings.loadModelsFailed')" />
                        <span v-else-if="modelOptions.length === 0" class="hint">
                            {{ t("settings.pricingNoModels") }}
                        </span>
                    </label>
                    <label class="field">
                        <span class="field-label">
                            {{ t("settings.priceInput") }}
                            <small>{{ t("settings.pricePerMillionShort") }}</small>
                        </span>
                        <input v-model="form.prompt" type="number" min="0" step="any" inputmode="decimal" />
                    </label>
                    <label class="field">
                        <span class="field-label">
                            {{ t("settings.priceOutput") }}
                            <small>{{ t("settings.pricePerMillionShort") }}</small>
                        </span>
                        <input v-model="form.completion" type="number" min="0" step="any" inputmode="decimal" />
                    </label>
                    <label class="field">
                        <span class="field-label">
                            {{ t("settings.priceCacheRead") }}
                            <small>{{ t("settings.pricePerMillionShort") }}</small>
                        </span>
                        <input v-model="form.cacheRead" type="number" min="0" step="any" inputmode="decimal" />
                    </label>
                    <label class="field">
                        <span class="field-label">
                            {{ t("settings.priceCacheWrite") }}
                            <small>{{ t("settings.pricePerMillionShort") }}</small>
                        </span>
                        <input v-model="form.cacheWrite" type="number" min="0" step="any" inputmode="decimal" />
                    </label>
                </div>
                <StatusNote :message="formError || null" />
                <div class="form-actions">
                    <button v-if="editing" type="button" class="btn btn-tertiary" @click="cancelEdit">
                        {{ t("page.cancel") }}
                    </button>
                    <button type="submit" class="btn btn-secondary" :disabled="saving">
                        {{ saving ? t("settings.saving") : t("page.saveKey") }}
                    </button>
                </div>
            </form>
        </template>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, reactive, ref, watch } from "vue";
import { t } from "@/i18n";
import StatusNote from "@/shared/components/StatusNote.vue";
import { toastError, toastSuccess } from "@/shared/composables/useToast";
import { PROVIDER_OPTIONS, providerLabel } from "@/shared/config/providers";
import {
    deletePricing,
    getSettings,
    listPricing,
    savePricing,
    type PricingEntryDto,
} from "@/features/admin/api/settings";

// Admin-editable model rates (USD per 1M tokens). Refreshing a provider's
// model list in the admin form seeds published rates for its selected models;
// rows saved here are marked manual so refreshes never clobber them. The
// model picker lists the provider's selected models from the instance
// settings, not a free-text id.

const entries = ref<PricingEntryDto[]>([]);
const loading = ref(true);
const loadError = ref(false);
const saving = ref(false);
const busy = ref(false);
const formError = ref("");
// Key (`provider/model`) of the entry being edited; null = adding a new row.
const editing = ref<string | null>(null);

const allowedModels = ref<string[]>([]);
const modelsLoading = ref(false);
const modelsError = ref(false);
let modelsRequest = 0;

const form = reactive({
    provider: PROVIDER_OPTIONS[0]?.id ?? "commandcode",
    model: "",
    prompt: "",
    completion: "",
    cacheRead: "",
    cacheWrite: "",
});

const modelOptions = computed(() => {
    const list = allowedModels.value.map((id) => ({ id, label: id }));
    if (editing.value && form.model && !list.some((m) => m.id === form.model)) {
        list.unshift({ id: form.model, label: form.model });
    }
    return list;
});

watch(
    () => form.provider,
    (provider, previous) => {
        if (!editing.value && provider !== previous) form.model = "";
        void loadModels(provider);
    },
    { immediate: true },
);

onMounted(load);

async function loadModels(provider: string): Promise<void> {
    const requestId = ++modelsRequest;
    modelsLoading.value = true;
    modelsError.value = false;
    allowedModels.value = [];
    try {
        const settings = await getSettings();
        if (requestId !== modelsRequest) return;
        allowedModels.value = settings.providers.find((p) => p.provider === provider)?.models ?? [];
    } catch {
        if (requestId === modelsRequest) modelsError.value = true;
    } finally {
        if (requestId === modelsRequest) modelsLoading.value = false;
    }
}

async function load(): Promise<void> {
    loading.value = true;
    loadError.value = false;
    try {
        entries.value = await listPricing();
    } catch {
        loadError.value = true;
    } finally {
        loading.value = false;
    }
}

function entryKey(entry: { provider: string; model: string }): string {
    return `${entry.provider}/${entry.model}`;
}

function rateLabel(value: number | null): string {
    if (value === null) return "—";
    return `$${value.toFixed(value < 0.1 ? 3 : 2).replace(/\.?0+$/, "")}`;
}

function rateInputsValid(): boolean {
    return [form.prompt, form.completion, form.cacheRead, form.cacheWrite].every((raw) => {
        const trimmed = String(raw).trim();
        return trimmed === "" || (Number.isFinite(Number(trimmed)) && Number(trimmed) >= 0);
    });
}

function toRate(raw: string | number): number | null {
    const trimmed = String(raw).trim();
    return trimmed === "" ? null : Number(trimmed);
}

function edit(entry: PricingEntryDto): void {
    editing.value = entryKey(entry);
    form.provider = entry.provider;
    form.model = entry.model;
    form.prompt = entry.prompt === null ? "" : String(entry.prompt);
    form.completion = entry.completion === null ? "" : String(entry.completion);
    form.cacheRead = entry.cache_read === null ? "" : String(entry.cache_read);
    form.cacheWrite = entry.cache_write === null ? "" : String(entry.cache_write);
    formError.value = "";
}

function clearForm(): void {
    editing.value = null;
    form.model = "";
    form.prompt = "";
    form.completion = "";
    form.cacheRead = "";
    form.cacheWrite = "";
    formError.value = "";
}

function cancelEdit(): void {
    clearForm();
}

function sortEntries(list: PricingEntryDto[]): PricingEntryDto[] {
    return [...list].sort((a, b) => a.provider.localeCompare(b.provider) || a.model.localeCompare(b.model));
}

async function save(): Promise<void> {
    const model = form.model.trim();
    if (!model) {
        formError.value = t("settings.pricingModelRequired");
        return;
    }
    if (!rateInputsValid()) {
        formError.value = t("settings.pricingInvalidRate");
        return;
    }
    saving.value = true;
    formError.value = "";
    try {
        const saved = await savePricing({
            provider: form.provider,
            model,
            prompt: toRate(form.prompt),
            completion: toRate(form.completion),
            cache_read: toRate(form.cacheRead),
            cache_write: toRate(form.cacheWrite),
        });
        const key = entryKey(saved);
        const rest = entries.value.filter((e) => entryKey(e) !== key);
        entries.value = sortEntries([...rest, saved]);
        toastSuccess("settings.pricingSaved");
        clearForm();
    } catch {
        formError.value = t("settings.pricingSaveFailed");
    } finally {
        saving.value = false;
    }
}

async function remove(entry: PricingEntryDto): Promise<void> {
    busy.value = true;
    try {
        await deletePricing(entry.provider, entry.model);
        entries.value = entries.value.filter((e) => entryKey(e) !== entryKey(entry));
        if (editing.value === entryKey(entry)) clearForm();
    } catch {
        toastError("settings.pricingDeleteFailed");
    } finally {
        busy.value = false;
    }
}
</script>

<style lang="scss" scoped>
.pricing {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    margin-top: 1.2rem;
}

.pricing-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0;
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
    line-height: 1.45;
}

.pricing-list {
    list-style: none;
    margin: 0;
    padding: 0;
}

.pricing-row {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.6rem 0.2rem;
    border-bottom: 1px solid var(--border);

    &:last-child {
        border-bottom: none;
    }
}

.row-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;

    .provider {
        color: var(--muted);
        font-size: 0.78rem;
    }

    .model {
        color: var(--text);
        font-family: var(--font-mono);
        font-size: 0.78rem;
        overflow-wrap: anywhere;
    }

    .source {
        border: 1px solid var(--border);
        border-radius: 0.3rem;
        color: var(--muted);
        font-size: 0.65rem;
        padding: 0.05rem 0.3rem;
        white-space: nowrap;

        &.manual {
            color: var(--hz-2);
            border-color: color-mix(in oklab, var(--hz-2) 45%, var(--border));
        }
    }
}

.row-body {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
    font-size: 0.78rem;
    color: var(--muted);

    .rate b {
        color: var(--text);
        font-weight: 600;
        font-variant-numeric: tabular-nums;
    }

    .row-actions {
        margin-left: auto;
        display: flex;
        gap: 0.3rem;
    }
}

.pricing-form {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    margin-top: 0.3rem;
    padding-top: 0.8rem;
    border-top: 1px solid var(--border);
}

.form-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.7rem;

    @media all and (max-width: variables.$s) {
        grid-template-columns: 1fr;
    }
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    min-width: 0;

    .field-label {
        color: var(--muted);
        font-size: 0.8rem;

        small {
            margin-left: 0.25rem;
            opacity: 0.8;
        }
    }

    select,
    input {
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

.form-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
}
</style>
