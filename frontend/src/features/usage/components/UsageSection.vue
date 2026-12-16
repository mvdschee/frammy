<template>
    <div class="usage">
        <h3 class="block-title">{{ t("usage.title") }}</h3>
        <p class="hint">{{ t("usage.intro") }}</p>

        <StatusNote v-if="failed" :message="t('usage.loadFailed')" />
        <p v-else-if="loading" class="hint">{{ t("page.loading") }}</p>
        <template v-else-if="report">
            <p v-if="report.providers.length === 0" class="empty">{{ t("usage.empty") }}</p>
            <template v-else>
                <section class="chart-section">
                    <h4 class="chart-title">{{ t("usage.tokens") }}</h4>
                    <p v-if="!tokenChart.hasData" class="empty">{{ t("usage.noTokens") }}</p>
                    <div v-else class="chart" role="img" :aria-label="t('usage.chartTokensAria')">
                        <div v-for="col in tokenChart.columns" :key="col.month" class="column">
                            <span class="col-total">{{ formatTokens(col.total) }}</span>
                            <div class="track">
                                <div class="stack" :style="{ height: `${col.height}%` }">
                                    <span
                                        v-for="seg in col.segments"
                                        :key="seg.provider"
                                        class="segment"
                                        :style="{
                                            height: `${seg.share}%`,
                                            background: colorFor(seg.provider),
                                        }"
                                        :title="`${providerLabel(seg.provider)} · ${formatTokens(seg.value)}`"
                                    />
                                </div>
                            </div>
                            <span class="month">{{ formatMonth(col.month) }}</span>
                        </div>
                    </div>
                </section>

                <section class="chart-section">
                    <h4 class="chart-title">{{ t("usage.spend") }}</h4>
                    <p v-if="!spendChart.hasData" class="empty">{{ t("usage.noSpend") }}</p>
                    <div v-else class="chart" role="img" :aria-label="t('usage.chartSpendAria')">
                        <div v-for="col in spendChart.columns" :key="col.month" class="column">
                            <span class="col-total">{{ formatUsd(col.total) }}</span>
                            <div class="track">
                                <div class="stack" :style="{ height: `${col.height}%` }">
                                    <span
                                        v-for="seg in col.segments"
                                        :key="seg.provider"
                                        class="segment"
                                        :style="{
                                            height: `${seg.share}%`,
                                            background: colorFor(seg.provider),
                                        }"
                                        :title="`${providerLabel(seg.provider)} · ${formatUsd(seg.value)}`"
                                    />
                                </div>
                            </div>
                            <span class="month">{{ formatMonth(col.month) }}</span>
                        </div>
                    </div>
                </section>

                <section class="provider-section">
                    <h4 class="chart-title">{{ t("usage.providers") }}</h4>
                    <ul class="provider-list">
                        <li v-for="p in report.providers" :key="p.provider" class="provider-row">
                            <div class="provider-head">
                                <span class="swatch" :style="{ background: colorFor(p.provider) }"></span>
                                <span class="provider-name">{{ providerLabel(p.provider) }}</span>
                                <span class="months">
                                    {{ t("usage.monthsWithActivity").replace("{n}", String(p.months)) }}
                                </span>
                            </div>
                            <div class="provider-figures">
                                <div class="figure">
                                    <span class="figure-label">{{ t("usage.tokens") }}</span>
                                    <span v-if="totalTokens(p) !== null" class="figure-value">
                                        {{ formatTokens(totalTokens(p)!) }}
                                    </span>
                                    <span v-else class="figure-missing">
                                        {{ t("usage.noTokensForProvider") }}
                                    </span>
                                </div>
                                <div class="figure">
                                    <span class="figure-label">{{ t("usage.spend") }}</span>
                                    <div v-if="p.cost_usd !== null" class="figure-value">
                                        <span>{{ formatUsd(p.cost_usd) }}</span>
                                        <span class="tag" :class="{ computed: p.estimated }">
                                            {{ p.estimated ? t("usage.computed") : t("usage.reported") }}
                                        </span>
                                    </div>
                                    <span v-else class="figure-missing">
                                        {{ t("usage.noCostForProvider") }}
                                    </span>
                                </div>
                            </div>
                        </li>
                    </ul>
                </section>
            </template>
        </template>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { providerLabel } from "@/shared/config/providers";
import StatusNote from "@/shared/components/StatusNote.vue";
import { getUsage, type UsageReportDto } from "@/features/usage/api/usage";

// Months requested from GET /usage: the panel is a recent-activity view, not
// a billing ledger.
const WINDOW_MONTHS = 6;

const report = ref<UsageReportDto | null>(null);
const loading = ref(true);
const failed = ref(false);
const language = useLang();

onMounted(load);

async function load(): Promise<void> {
    loading.value = true;
    failed.value = false;
    try {
        report.value = await getUsage(WINDOW_MONTHS);
    } catch {
        failed.value = true;
    } finally {
        loading.value = false;
    }
}

interface Segment {
    provider: string;
    value: number;
    share: number;
}

interface ChartColumn {
    month: string;
    total: number;
    height: number;
    segments: Segment[];
}

type Chart = { columns: ChartColumn[]; hasData: boolean };

// Months arrive newest-first; draw left-to-right chronologically.
const months = computed(() => [...(report.value?.months ?? [])].reverse());

function chartFor(kind: "tokens" | "spend"): Chart {
    let hasData = false;
    const raw = months.value.map((month) => {
        const segments = month.providers.flatMap((p) => {
            if (kind === "tokens") {
                if (p.prompt_tokens === null && p.completion_tokens === null) return [];
                hasData = true;
                return [
                    {
                        provider: p.provider,
                        value: (p.prompt_tokens ?? 0) + (p.completion_tokens ?? 0),
                    },
                ];
            }
            if (p.cost_usd === null) return [];
            hasData = true;
            return [{ provider: p.provider, value: p.cost_usd }];
        });
        const total = segments.reduce((sum, s) => sum + s.value, 0);
        return { month: month.month, total, segments };
    });
    const max = Math.max(...raw.map((r) => r.total), 0) || 1;
    const columns = raw.map((r) => ({
        month: r.month,
        total: r.total,
        height: (r.total / max) * 100,
        segments: r.segments
            .filter((s) => s.value > 0)
            .map((s) => ({
                ...s,
                share: r.total > 0 ? (s.value / r.total) * 100 : 0,
            })),
    }));
    return { columns, hasData };
}

const tokenChart = computed(() => chartFor("tokens"));
const spendChart = computed(() => chartFor("spend"));

// Violet horizon ramp only (theme rule): distinct steps per known provider.
const PROVIDER_COLORS: Record<string, string> = {
    commandcode: "var(--hz-2)",
    openrouter: "var(--hz-3)",
    runware: "var(--hz-4)",
    local: "var(--hz-1)",
};

function colorFor(provider: string): string {
    return PROVIDER_COLORS[provider] ?? "var(--muted)";
}

function totalTokens(p: { prompt_tokens: number | null; completion_tokens: number | null }): number | null {
    if (p.prompt_tokens === null && p.completion_tokens === null) return null;
    return (p.prompt_tokens ?? 0) + (p.completion_tokens ?? 0);
}

function formatMonth(month: string): string {
    const [year, monthNumber] = month.split("-").map(Number);
    if (!year || !monthNumber) return month;
    return new Intl.DateTimeFormat(language.value, {
        month: "short",
        year: "numeric",
        timeZone: "UTC",
    }).format(new Date(Date.UTC(year, monthNumber - 1, 1)));
}

function formatTokens(value: number): string {
    return new Intl.NumberFormat(language.value, {
        notation: "compact",
        maximumFractionDigits: 1,
    }).format(value);
}

function formatUsd(value: number): string {
    return new Intl.NumberFormat(language.value, {
        style: "currency",
        currency: "USD",
        maximumFractionDigits: value > 0 && value < 0.01 ? 4 : 2,
    }).format(value);
}
</script>

<style lang="scss" scoped>
.usage {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
}

.block-title {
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

.empty {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0;
}

.chart-section,
.provider-section {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
}

.chart-title {
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--text);
    margin: 0;
}

.chart {
    display: flex;
    align-items: flex-end;
    gap: 0.6rem;
    padding: 0.8rem 0.6rem 0.4rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    background: var(--bg);
}

.column {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.3rem;
}

.col-total {
    font-size: 0.68rem;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
}

.track {
    width: 100%;
    max-width: 3rem;
    height: 8rem;
    display: flex;
    align-items: flex-end;
    border-bottom: 1px solid var(--border);
}

.stack {
    width: 100%;
    display: flex;
    flex-direction: column-reverse;
    border-radius: 0.15rem 0.15rem 0 0;
    overflow: hidden;
}

.segment {
    display: block;
    width: 100%;
}

.month {
    font-size: 0.72rem;
    color: var(--muted);
    white-space: nowrap;
}

.provider-list {
    list-style: none;
    margin: 0;
    padding: 0;
}

.provider-row {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0.65rem 0.2rem;
    border-bottom: 1px solid var(--border);

    &:last-child {
        border-bottom: none;
    }
}

.provider-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;

    .swatch {
        width: 0.65rem;
        height: 0.65rem;
        flex-shrink: 0;
        border-radius: 0.15rem;
    }

    .provider-name {
        color: var(--text);
        font-size: 0.9rem;
        font-weight: 600;
    }

    .months {
        color: var(--muted);
        font-size: 0.75rem;
    }
}

.provider-figures {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.8rem;

    @media all and (max-width: variables.$s) {
        grid-template-columns: 1fr;
    }
}

.figure {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    min-width: 0;
}

.figure-label {
    color: var(--muted);
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
}

.figure-value {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    color: var(--text);
    font-size: 0.85rem;
    font-variant-numeric: tabular-nums;
}

.figure-missing {
    color: var(--muted);
    font-size: 0.78rem;
    line-height: 1.4;
}

.tag {
    border: 1px solid var(--border);
    border-radius: 0.3rem;
    padding: 0.05rem 0.3rem;
    font-size: 0.65rem;
    color: var(--muted);
    white-space: nowrap;

    &.computed {
        color: var(--hz-2);
        border-color: color-mix(in oklab, var(--hz-2) 45%, var(--border));
    }
}
</style>
