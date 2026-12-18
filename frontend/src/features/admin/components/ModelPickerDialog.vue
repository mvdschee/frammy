<template>
    <Teleport to="body">
        <div v-if="open" class="overlay" @click.self="emit('close')">
            <div ref="panel" class="panel" role="dialog" aria-modal="true" :aria-label="provider" tabindex="-1">
                <header class="head">
                    <div class="head-copy">
                        <h2 class="title">{{ provider }}</h2>
                        <p class="subtitle">{{ t("settings.pickerSubtitle") }}</p>
                    </div>
                    <button class="close" :aria-label="t('page.close')" @click="emit('close')">
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M18 6L6 18M6 6l12 12" />
                        </svg>
                    </button>
                </header>

                <div class="controls">
                    <input
                        ref="searchInput"
                        v-model="query"
                        type="search"
                        :placeholder="t('settings.searchModels')"
                        :aria-label="t('settings.searchModels')"
                    />
                    <div class="filters" role="group" :aria-label="t('settings.filterModels')">
                        <button type="button" :aria-pressed="filter === 'all'" @click="filter = 'all'">
                            {{ t("settings.filterAll") }}
                        </button>
                        <button type="button" :aria-pressed="filter === 'selected'" @click="filter = 'selected'">
                            {{ t("settings.filterSelected") }} ({{ selected.length }})
                        </button>
                        <button v-if="hasFree" type="button" :aria-pressed="filter === 'free'" @click="filter = 'free'">
                            {{ t("settings.freeModel") }}
                        </button>
                    </div>
                </div>
                <p class="hint">{{ t("settings.testHint") }}</p>

                <div class="table">
                    <div class="thead" aria-hidden="true">
                        <span></span>
                        <span>{{ t("settings.modelColumn") }}</span>
                        <span class="cells">
                            <span class="num">
                                {{ t("settings.contextLabel") }}
                                <small>{{ t("settings.tokens") }}</small>
                            </span>
                            <span class="num">
                                {{ t("settings.priceInput") }}
                                <small>{{ t("settings.pricePerMillionShort") }}</small>
                            </span>
                            <span class="num">
                                {{ t("settings.priceOutput") }}
                                <small>{{ t("settings.pricePerMillionShort") }}</small>
                            </span>
                        </span>
                        <span></span>
                    </div>

                    <div class="body">
                        <p v-if="loading" class="empty">{{ t("settings.loadingModels") }}</p>
                        <StatusNote v-else-if="error" :message="t('settings.loadModelsFailed')" />
                        <ul v-else class="model-list">
                            <li
                                v-for="(m, index) in filtered"
                                :key="m.id"
                                class="model"
                                :class="{ chosen: selected.includes(m.id) }"
                            >
                                <input
                                    :id="`model-pick-${index}`"
                                    class="check"
                                    type="checkbox"
                                    :checked="selected.includes(m.id)"
                                    @change="emit('toggle', m.id)"
                                />
                                <label class="ident" :for="`model-pick-${index}`">
                                    <span class="model-title">
                                        <span class="model-name">{{ m.name }}</span>
                                        <span v-if="m.id.endsWith(':free')" class="free-tag">
                                            {{ t("settings.freeModel") }}
                                        </span>
                                    </span>
                                    <span v-if="m.name !== m.id" class="model-id">{{ m.id }}</span>
                                </label>
                                <span class="cells">
                                    <span class="metric">
                                        <span class="metric-label">{{ t("settings.contextLabel") }}</span>
                                        <input
                                            v-if="selected.includes(m.id)"
                                            class="context-input"
                                            type="number"
                                            min="1"
                                            step="1"
                                            inputmode="numeric"
                                            :aria-label="`${t('settings.contextLabel')} ${t('settings.tokens')}`"
                                            :value="contextText(m)"
                                            @change="onContextChange(m.id, $event)"
                                        />
                                        <span v-else class="metric-value">
                                            {{ m.context_length !== null ? contextLabel(m.context_length) : "—" }}
                                        </span>
                                    </span>
                                    <span class="metric">
                                        <span class="metric-label">{{ t("settings.priceInput") }}</span>
                                        <span class="metric-value">{{ priceLabel(m.pricing?.prompt ?? null) }}</span>
                                    </span>
                                    <span class="metric">
                                        <span class="metric-label">{{ t("settings.priceOutput") }}</span>
                                        <span class="metric-value">{{
                                            priceLabel(m.pricing?.completion ?? null)
                                        }}</span>
                                    </span>
                                    <span v-if="cacheLine(m)" class="cache-line">{{ cacheLine(m) }}</span>
                                </span>
                                <span class="verify-slot">
                                    <button
                                        v-if="selected.includes(m.id) && verifications[m.id]"
                                        class="verify-badge"
                                        :class="badge(verifications[m.id]).cls"
                                        :disabled="verifying"
                                        :title="verifications[m.id].detail ?? ''"
                                        @click="emit('verify', [m.id])"
                                    >
                                        {{ badge(verifications[m.id]).label }}
                                    </button>
                                    <button
                                        v-else-if="selected.includes(m.id)"
                                        class="verify-badge"
                                        :disabled="verifying"
                                        :title="t('settings.test')"
                                        @click="emit('verify', [m.id])"
                                    >
                                        {{ t("settings.test") }}
                                    </button>
                                </span>
                            </li>
                            <li v-if="filtered.length === 0" class="empty">{{ emptyLabel }}</li>
                        </ul>
                    </div>
                </div>

                <footer class="foot">
                    <span class="count">{{ selected.length }} {{ t("settings.modelsAllowed") }}</span>
                    <div class="foot-actions">
                        <button
                            class="btn btn-secondary btn-sm"
                            :disabled="verifying || selected.length === 0"
                            @click="emit('verify', selected)"
                        >
                            {{ verifying ? t("settings.testing") : t("settings.testAll") }}
                        </button>
                        <button class="btn btn-primary" @click="emit('close')">{{ t("settings.done") }}</button>
                    </div>
                </footer>
            </div>
        </div>
    </Teleport>
</template>

<script lang="ts" setup>
import { computed, nextTick, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import StatusNote from "@/shared/components/StatusNote.vue";
import type { ModelInfoDto, ModelVerificationDto } from "@/features/admin/api/settings";

const props = defineProps<{
    open: boolean;
    provider: string;
    models: ModelInfoDto[];
    loading: boolean;
    error: boolean;
    selected: string[];
    contextWindows: Record<string, number>;
    verifications: Record<string, ModelVerificationDto>;
    verifying: boolean;
}>();

const emit = defineEmits<{
    close: [];
    toggle: [id: string];
    verify: [models: string[]];
    contextChange: [id: string, value: number | null];
}>();

type Filter = "all" | "selected" | "free";

const query = ref("");
const filter = ref<Filter>("all");
const panel = ref<HTMLElement | null>(null);
const searchInput = ref<HTMLInputElement | null>(null);
let previousOverflow = "";

const hasFree = computed(() => props.models.some((m) => m.id.endsWith(":free")));

const filtered = computed(() => {
    const q = query.value.trim().toLowerCase();
    return props.models.filter((m) => {
        if (filter.value === "selected" && !props.selected.includes(m.id)) return false;
        if (filter.value === "free" && !m.id.endsWith(":free")) return false;
        return !q || m.id.toLowerCase().includes(q) || m.name.toLowerCase().includes(q);
    });
});

const emptyLabel = computed(() => {
    if (filter.value === "selected" && props.selected.length === 0) return t("settings.noModelsSelected");
    return t("settings.noModelsMatch");
});

// USD per 1M tokens; strip trailing zeros ("0.5" not "0.500").
function formatPrice(value: number): string {
    return value.toFixed(value < 0.1 ? 3 : 2).replace(/\.?0+$/, "");
}

function priceLabel(value: number | null): string {
    return value === null ? "—" : `$${formatPrice(value)}`;
}

function cacheLine(m: ModelInfoDto): string | null {
    if (!m.pricing) return null;
    const parts: string[] = [];
    if (m.pricing.cache_read !== null) {
        parts.push(`${t("settings.priceCacheRead")} $${formatPrice(m.pricing.cache_read)}`);
    }
    if (m.pricing.cache_write !== null) {
        parts.push(`${t("settings.priceCacheWrite")} $${formatPrice(m.pricing.cache_write)}`);
    }
    return parts.length > 0 ? parts.join(" · ") : null;
}

// Context window as a compact label ("128K", "1M").
function contextLabel(tokens: number): string {
    if (tokens >= 1_000_000) return `${Math.round(tokens / 1_000_000)}M`;
    return `${Math.round(tokens / 1_000)}K`;
}

// The editable value for a selected model: the locally saved window, or the
// provider's live value when nothing is saved yet.
function contextText(m: ModelInfoDto): string {
    const value = props.contextWindows[m.id] ?? m.context_length;
    return value === null || value === undefined ? "" : String(value);
}

// Empty or invalid clears the local override (the live value then applies).
function onContextChange(id: string, event: Event): void {
    const raw = (event.target as HTMLInputElement).value.trim();
    const value = raw === "" ? Number.NaN : Number(raw);
    emit("contextChange", id, Number.isInteger(value) && value > 0 ? value : null);
}

function badge(v: ModelVerificationDto): { cls: string; label: string } {
    if (v.status === "ok") return { cls: "ok", label: t("settings.works") };
    if (v.status === "zdr") return { cls: "zdr", label: t("settings.noZdr") };
    return { cls: "error", label: t("settings.failed") };
}

function onKeydown(event: KeyboardEvent): void {
    if (event.key === "Escape") {
        emit("close");
        return;
    }
    if (event.key !== "Tab" || !panel.value) return;

    const focusables = Array.from(
        panel.value.querySelectorAll<HTMLElement>(
            'button:not([disabled]), input:not([disabled]), [href], [tabindex]:not([tabindex="-1"])',
        ),
    );
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const current = document.activeElement;
    if (event.shiftKey && (current === first || current === panel.value)) {
        event.preventDefault();
        last.focus();
    } else if (!event.shiftKey && current === last) {
        event.preventDefault();
        first.focus();
    }
}

watch(
    () => props.open,
    (open) => {
        if (open) {
            query.value = "";
            filter.value = "all";
            previousOverflow = document.body.style.overflow;
            document.body.style.overflow = "hidden";
            window.addEventListener("keydown", onKeydown);
            nextTick(() => searchInput.value?.focus());
        } else {
            document.body.style.overflow = previousOverflow;
            window.removeEventListener("keydown", onKeydown);
        }
    },
);

onUnmounted(() => {
    if (props.open) document.body.style.overflow = previousOverflow;
    window.removeEventListener("keydown", onKeydown);
});
</script>

<style lang="scss" scoped>
.overlay {
    position: fixed;
    inset: 0;
    z-index: 110;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
    background: rgb(0 0 0 / 0.5);
}

.panel {
    width: 58rem;
    max-width: 100%;
    max-height: 85vh;
    display: flex;
    flex-direction: column;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    overflow: hidden;

    &:focus {
        outline: none;
    }
}

.head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 1rem;
    padding: 1.1rem 1.4rem 0.8rem;

    .title {
        font-family: var(--display);
        font-weight: 400;
        font-size: 1.6rem;
        line-height: 1.15;
        margin: 0;
    }

    .subtitle {
        color: var(--muted);
        font-size: 0.85rem;
        margin: 0.25rem 0 0;
        max-width: 34rem;
    }
}

.close {
    display: grid;
    place-items: center;
    width: 2.75rem;
    height: 2.75rem;
    flex-shrink: 0;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--muted);
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }
}

.icon {
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
}

.controls {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.6rem 1.4rem 0;

    input[type="search"] {
        flex: 1;
        min-width: 0;
        background: var(--bg);
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        color: var(--text);
        padding: 0.5rem 0.7rem;
        font: inherit;
        outline: none;
        transition:
            border-color 0.15s ease-out,
            box-shadow 0.15s ease-out;

        &:focus {
            border-color: var(--accent);
            box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 28%, transparent);
        }
    }
}

.filters {
    display: flex;
    align-items: center;
    gap: 0.15rem;
    flex-shrink: 0;

    button {
        border: none;
        border-radius: 0.35rem;
        background: none;
        color: var(--muted);
        padding: 0.4rem 0.55rem;
        font: inherit;
        font-size: 0.8rem;
        cursor: pointer;
        white-space: nowrap;
        transition: background 0.15s ease-out;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }

        &[aria-pressed="true"] {
            background: color-mix(in oklab, var(--accent) 20%, transparent);
            color: var(--text);
        }
    }
}

.hint {
    color: var(--muted);
    font-size: 0.78rem;
    margin: 0.45rem 1.4rem 0;
}

.table {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    margin-top: 0.75rem;
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
}

.thead,
.model {
    display: grid;
    grid-template-columns: 1.15rem minmax(0, 1fr) 17.5rem 5.75rem;
    column-gap: 0.75rem;
    align-items: center;
    padding-inline: 1.4rem;
}

.thead {
    flex-shrink: 0;
    padding-block: 0.5rem;
    color: var(--muted);
    font-size: 0.72rem;
    border-bottom: 1px solid var(--border);

    .cells {
        text-align: right;
    }

    .num {
        display: flex;
        flex-direction: column;
        gap: 0.05rem;
    }

    small {
        font-size: 0.65rem;
        color: color-mix(in oklab, var(--muted) 80%, transparent);
    }
}

.body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
}

.model-list {
    list-style: none;
    margin: 0;
    padding: 0;
}

.model {
    align-items: center;
    padding-block: 0.6rem;
    border-bottom: 1px solid color-mix(in oklab, var(--border) 55%, transparent);
    transition: background 0.15s ease-out;

    &:last-child {
        border-bottom: none;
    }

    &:hover {
        background: var(--hover);
    }

    &.chosen {
        background: color-mix(in oklab, var(--accent) 9%, transparent);

        &:hover {
            background: color-mix(in oklab, var(--accent) 13%, transparent);
        }
    }
}

.check {
    appearance: none;
    position: relative;
    width: 1.1rem;
    height: 1.1rem;
    margin: 0;
    border: 1px solid var(--border);
    border-radius: 0.3rem;
    background: var(--bg);
    cursor: pointer;
    transition:
        background 0.15s ease-out,
        border-color 0.15s ease-out;

    &:checked {
        background: var(--accent);
        border-color: var(--accent);

        &::after {
            content: "";
            position: absolute;
            left: 0.32rem;
            top: 0.12rem;
            width: 0.28rem;
            height: 0.55rem;
            border: solid var(--text);
            border-width: 0 2px 2px 0;
            transform: rotate(45deg);
        }
    }
}

.ident {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
    cursor: pointer;
}

.model-title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.15rem 0.45rem;
    min-width: 0;
}

.model-name {
    color: var(--text);
    font-size: 0.9rem;
    overflow-wrap: anywhere;
}

.model-id {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: 0.7rem;
    overflow-wrap: anywhere;
}

.free-tag {
    border: 1px solid color-mix(in oklab, var(--hz-2) 45%, var(--border));
    border-radius: 0.3rem;
    color: var(--hz-2);
    font-size: 0.68rem;
    padding: 0.05rem 0.3rem;
    white-space: nowrap;
}

.cells {
    display: grid;
    grid-template-columns: 4.5rem 5.75rem 5.75rem;
    column-gap: 0.75rem;
    align-items: start;
}

.metric {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 0.1rem;
    min-width: 0;
    text-align: right;
}

.metric-label {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
    border: 0;
}

.metric-value {
    color: var(--text);
    font-size: 0.82rem;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
}

.context-input {
    width: 100%;
    padding: 0.15rem 0.35rem;
    border: 1px solid var(--border);
    border-radius: 0.4rem;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.78rem;
    font-variant-numeric: tabular-nums;
    text-align: right;
}

.cache-line {
    grid-column: 1 / -1;
    color: var(--muted);
    font-size: 0.7rem;
    margin-top: 0.15rem;
    text-align: right;
}

.verify-slot {
    display: flex;
    justify-content: flex-end;
}

.verify-badge {
    border: 1px solid var(--border);
    border-radius: 0.4rem;
    background: var(--bg);
    color: var(--muted);
    font: inherit;
    font-size: 0.72rem;
    padding: 0.15rem 0.45rem;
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

.empty {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0;
    padding: 0.9rem 1.4rem;
}

.foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.8rem 1.4rem;

    .count {
        color: var(--muted);
        font-size: 0.85rem;
        font-variant-numeric: tabular-nums;
    }
}

.foot-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
}

@media all and (max-width: variables.$s) {
    .overlay {
        padding: 0.5rem;
    }

    .panel {
        max-height: 100%;
    }

    .head {
        padding: 1rem 1rem 0.6rem;
    }

    .controls {
        flex-direction: column;
        align-items: stretch;
        padding-inline: 1rem;

        input[type="search"] {
            font-size: 1rem;
        }
    }

    .filters {
        overflow-x: auto;
    }

    .hint {
        margin-inline: 1rem;
    }

    .thead {
        display: none;
    }

    .model {
        grid-template-columns: 1.15rem minmax(0, 1fr) auto;
        grid-template-areas:
            "check ident verify"
            ". cells cells";
        row-gap: 0.5rem;
        align-items: start;
        padding: 0.7rem 1rem;
    }

    .check {
        grid-area: check;
        margin-top: 0.15rem;
    }

    .ident {
        grid-area: ident;
    }

    .cells {
        grid-area: cells;
        grid-template-columns: repeat(3, minmax(0, 1fr));
        column-gap: 0.5rem;
    }

    .metric {
        align-items: flex-start;
        text-align: left;
    }

    .metric-label {
        position: static;
        width: auto;
        height: auto;
        margin: 0 0 0.1rem;
        overflow: visible;
        clip: auto;
        display: block;
        color: var(--muted);
        font-size: 0.68rem;
    }

    .cache-line {
        text-align: left;
    }

    .verify-slot {
        grid-area: verify;
    }

    .empty {
        padding-inline: 1rem;
    }

    .foot {
        flex-wrap: wrap;
        padding: 0.7rem 1rem;
    }

    .foot-actions {
        margin-left: auto;
    }
}
</style>
