<template>
    <div class="usage">
        <div class="usage-head">
            <h3 class="block-title">{{ t("usage.title") }}</h3>
            <button v-if="failed" type="button" class="retry" @click="load">{{ t("usage.retry") }}</button>
        </div>
        <p class="hint">{{ t("usage.intro") }}</p>

        <div v-if="failed" class="state">
            <StatusNote :message="t('usage.loadFailed')" />
        </div>

        <div v-else-if="loading" class="state" aria-busy="true">
            <span class="sr-only">{{ t("page.loading") }}</span>
            <div class="cards" aria-hidden="true">
                <section v-for="n in 2" :key="n" class="card skeleton-card">
                    <span class="sk sk-label" />
                    <span class="sk sk-value" />
                    <div class="sk-bars">
                        <span v-for="(h, i) in SKELETON_BARS" :key="i" class="sk sk-bar" :style="{ height: `${h}%` }" />
                    </div>
                    <div class="sk-axis">
                        <span class="sk sk-axis-label" />
                        <span class="sk sk-axis-label" />
                    </div>
                </section>
            </div>
            <div class="skeleton-list" aria-hidden="true">
                <span class="sk sk-section-title" />
                <div v-for="n in 2" :key="n" class="sk-provider">
                    <span class="sk sk-provider-name" />
                    <span class="sk sk-figure" />
                </div>
            </div>
        </div>

        <template v-else-if="report">
            <div class="cards">
                <section v-for="m in metrics" :key="m.kind" class="card" :aria-label="m.label">
                    <div class="card-head">
                        <svg class="metric-icon" :class="m.kind" viewBox="0 0 24 24" aria-hidden="true">
                            <template v-if="m.kind === 'tokens'">
                                <circle cx="12" cy="12" r="8" />
                                <path d="M12 8.5v7M8.5 12h7" />
                            </template>
                            <template v-else>
                                <path d="M12 5v14" />
                                <path
                                    d="M15.5 8.5c-.5-1.2-1.8-2-3.5-2-2 0-3.5 1.1-3.5 2.7 0 1.8 1.6 2.4 3.5 3 1.9.6 3.5 1.2 3.5 3 0 1.6-1.5 2.8-3.5 2.8-1.7 0-3.1-.8-3.6-2.1"
                                />
                            </template>
                        </svg>
                        <span class="metric-label">{{ m.label }}</span>
                    </div>
                    <div class="metric-value" :class="{ 'no-data': !m.chart.hasData }">{{ m.value }}</div>
                    <p v-if="!m.chart.hasData" class="metric-note">{{ m.emptyText }}</p>
                    <div class="plot" role="group" :aria-label="m.ariaLabel">
                        <div class="bars">
                            <Tooltip
                                v-for="(col, idx) in m.chart.columns"
                                :key="col.month"
                                class="slot-tip"
                                :align="tooltipAlign(idx, m.chart.columns.length)"
                                :label="columnTooltip(m, col)"
                            >
                                <span class="slot" tabindex="0" :aria-label="columnAria(m, col)">
                                    <span class="bar-area">
                                        <span
                                            v-if="col.total > 0"
                                            class="bar"
                                            :style="{ height: `${Math.max(col.height, 3)}%` }"
                                        >
                                            <span
                                                v-for="seg in col.segments"
                                                :key="seg.task"
                                                class="seg"
                                                :style="{
                                                    flexGrow: seg.value,
                                                    background: taskColor(seg.task),
                                                }"
                                            />
                                        </span>
                                        <span v-else class="zero" aria-hidden="true" />
                                    </span>
                                </span>
                            </Tooltip>
                        </div>
                        <div class="axis" aria-hidden="true">
                            <span>{{ m.startLabel }}</span>
                            <span>{{ m.endLabel }}</span>
                        </div>
                    </div>
                </section>
            </div>

            <div v-if="legendTasks.length > 0" class="legend">
                <span v-for="task in legendTasks" :key="task" class="legend-item">
                    <span class="swatch" :style="{ background: taskColor(task) }"></span>
                    {{ taskLabel(task) }}
                </span>
            </div>

            <p v-if="report.providers.length === 0" class="empty-note">{{ t("usage.empty") }}</p>

            <section v-if="providers.length > 0" class="provider-section">
                <h4 class="section-title">{{ t("usage.providers") }}</h4>
                <ul class="provider-list">
                    <li v-for="p in providers" :key="p.key" class="provider-row">
                        <div class="provider-identity">
                            <span class="swatch" :style="{ background: p.swatch }"></span>
                            <div class="provider-text">
                                <span class="provider-name">{{ p.label }}</span>
                                <span class="months">
                                    {{
                                        p.months === 1
                                            ? t("usage.monthWithActivity")
                                            : t("usage.monthsWithActivity").replace("{n}", String(p.months))
                                    }}
                                </span>
                            </div>
                        </div>
                        <div class="provider-figures">
                            <div class="figure">
                                <span class="figure-label">{{ t("usage.tokens") }}</span>
                                <span v-if="p.tokens !== null" class="figure-value">
                                    {{ formatTokens(p.tokens) }}
                                </span>
                                <Tooltip v-else :label="t('usage.noTokensForProvider')" align="end">
                                    <button
                                        type="button"
                                        class="figure-missing"
                                        :aria-label="t('usage.noTokensForProvider')"
                                    >
                                        {{ t("usage.notReported") }}
                                    </button>
                                </Tooltip>
                            </div>
                            <div class="figure">
                                <span class="figure-label">{{ t("usage.spend") }}</span>
                                <div v-if="p.cost !== null" class="figure-value">
                                    <span>{{ formatUsd(p.cost) }}</span>
                                    <span class="tag" :class="{ computed: p.estimated }">
                                        {{ p.estimated ? t("usage.computed") : t("usage.reported") }}
                                    </span>
                                </div>
                                <Tooltip v-else :label="t('usage.noCostForProvider')" align="end">
                                    <button
                                        type="button"
                                        class="figure-missing"
                                        :aria-label="t('usage.noCostForProvider')"
                                    >
                                        {{ t("usage.notReported") }}
                                    </button>
                                </Tooltip>
                            </div>
                        </div>
                    </li>
                </ul>
            </section>
        </template>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { providerLabel } from "@/shared/config/providers";
import StatusNote from "@/shared/components/StatusNote.vue";
import Tooltip from "@/shared/components/Tooltip.vue";
import { getUsage, type UsageReportDto } from "@/features/usage/api/usage";

// Months requested from GET /usage: the panel is a rolling recent-activity
// view, not a billing ledger.
const WINDOW_MONTHS = 6;
const SKELETON_BARS = [28, 52, 38, 74, 55, 42];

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
    task: string;
    value: number;
}

interface ChartColumn {
    month: string;
    total: number;
    height: number;
    segments: Segment[];
}

interface Chart {
    columns: ChartColumn[];
    hasData: boolean;
    tasks: string[];
    total: number;
}

// The rolling window always carries all six calendar months, even when the
// API only returns the months that had activity, so every slot has a place.
function rollingMonths(count: number): string[] {
    const now = new Date();
    const end = now.getUTCFullYear() * 12 + now.getUTCMonth();
    return Array.from({ length: count }, (_, index) => {
        const ordinal = end - (count - 1 - index);
        const year = Math.floor(ordinal / 12);
        const month = (ordinal % 12) + 1;
        return `${year}-${String(month).padStart(2, "0")}`;
    });
}

const monthWindow = computed(() => rollingMonths(WINDOW_MONTHS));
const taskMonthLookup = computed(
    () => new Map((report.value?.task_months ?? []).map((month) => [month.month, month.tasks])),
);

interface ProviderEntry {
    key: string;
    label: string;
    swatch: string;
    months: number;
    tokens: number | null;
    cost: number | null;
    estimated: boolean;
}

const providers = computed<ProviderEntry[]>(() =>
    (report.value?.providers ?? []).map((p) => ({
        key: p.provider,
        label: providerLabel(p.provider),
        swatch: PROVIDER_COLORS[p.provider] ?? "var(--muted)",
        months: p.months,
        tokens:
            p.prompt_tokens === null && p.completion_tokens === null
                ? null
                : (p.prompt_tokens ?? 0) + (p.completion_tokens ?? 0),
        cost: p.cost_usd,
        estimated: p.estimated,
    })),
);

function chartFor(kind: "tokens" | "spend"): Chart {
    let hasData = false;
    const seen = new Set<string>();
    const raw = monthWindow.value.map((month) => {
        const tasks = taskMonthLookup.value.get(month) ?? [];
        const segments = tasks.flatMap((task) => {
            if (kind === "tokens") {
                if (task.prompt_tokens === null && task.completion_tokens === null) return [];
                hasData = true;
                seen.add(task.task_type);
                return [
                    {
                        task: task.task_type,
                        value: (task.prompt_tokens ?? 0) + (task.completion_tokens ?? 0),
                    },
                ];
            }
            if (task.cost_usd === null) return [];
            hasData = true;
            seen.add(task.task_type);
            return [{ task: task.task_type, value: task.cost_usd }];
        });
        const total = segments.reduce((sum, s) => sum + s.value, 0);
        return { month, total, segments };
    });
    const max = Math.max(...raw.map((r) => r.total), 0);
    const columns = raw.map((r) => ({
        month: r.month,
        total: r.total,
        height: max > 0 ? (r.total / max) * 100 : 0,
        segments: r.segments.filter((s) => s.value > 0),
    }));
    return {
        columns,
        hasData,
        tasks: [...seen].sort((a, b) => taskRank(a) - taskRank(b)),
        total: columns.reduce((sum, column) => sum + column.total, 0),
    };
}

const tokenChart = computed(() => chartFor("tokens"));
const spendChart = computed(() => chartFor("spend"));

const legendTasks = computed(() => {
    if (!tokenChart.value.hasData && !spendChart.value.hasData) return [];
    const tasks = new Set([...tokenChart.value.tasks, ...spendChart.value.tasks]);
    return [...tasks].sort((a, b) => taskRank(a) - taskRank(b));
});

interface Metric {
    kind: "tokens" | "spend";
    label: string;
    value: string;
    emptyText: string;
    chart: Chart;
    ariaLabel: string;
    startLabel: string;
    endLabel: string;
    formatValue: (value: number) => string;
}

const metrics = computed<Metric[]>(() => {
    const start = monthWindow.value[0] ?? "";
    const end = monthWindow.value[monthWindow.value.length - 1] ?? "";
    const tokens = tokenChart.value;
    const spend = spendChart.value;
    return [
        {
            kind: "tokens",
            label: t("usage.totalTokens"),
            value: tokens.hasData ? formatTokens(tokens.total) : "—",
            emptyText: t("usage.noTokens"),
            chart: tokens,
            ariaLabel: t("usage.chartTokensAria"),
            startLabel: formatAxisMonth(start),
            endLabel: formatAxisMonth(end),
            formatValue: formatTokens,
        },
        {
            kind: "spend",
            label: t("usage.totalSpend"),
            value: spend.hasData ? formatUsd(spend.total) : "—",
            emptyText: t("usage.noSpend"),
            chart: spend,
            ariaLabel: t("usage.chartSpendAria"),
            startLabel: formatAxisMonth(start),
            endLabel: formatAxisMonth(end),
            formatValue: formatUsd,
        },
    ];
});

function tooltipAlign(index: number, length: number): "start" | "center" | "end" {
    if (length <= 2) return index === 0 ? "start" : "end";
    if (index <= 1) return "start";
    if (index >= length - 2) return "end";
    return "center";
}

function columnTooltip(metric: Metric, col: ChartColumn): string {
    const month = formatMonth(col.month);
    if (col.segments.length === 0) return `${month}\n${t("usage.monthEmpty")}`;
    const lines = col.segments.map((seg) => `${taskLabel(seg.task)} · ${metric.formatValue(seg.value)}`);
    return [`${month}`, `${metric.label}: ${metric.formatValue(col.total)}`, ...lines].join("\n");
}

function columnAria(metric: Metric, col: ChartColumn): string {
    const month = formatMonth(col.month);
    if (col.segments.length === 0) return `${month}: ${t("usage.monthEmpty")}`;
    const parts = col.segments.map((seg) => `${taskLabel(seg.task)} ${metric.formatValue(seg.value)}`);
    return `${month}, ${metric.label} ${metric.formatValue(col.total)}: ${parts.join(", ")}`;
}

// Neutral horizon ramp only (theme rule): distinct steps per known provider,
// muted for unknown ones.
const PROVIDER_COLORS: Record<string, string> = {
    commandcode: "var(--hz-2)",
    openrouter: "var(--hz-3)",
    runware: "var(--hz-4)",
    local: "var(--hz-1)",
};

const TASK_ORDER = ["chat", "compaction", "memories", "title", "instruction", "verification"];

// Violet horizon ramp only (theme rule): distinct steps per task type.
const TASK_COLORS: Record<string, string> = {
    chat: "var(--hz-3)",
    compaction: "var(--hz-4)",
    memories: "var(--hz-2)",
    title: "var(--hz-1)",
    instruction: "var(--hz-5)",
    verification: "var(--muted)",
};

function taskRank(task: string): number {
    const index = TASK_ORDER.indexOf(task);
    return index === -1 ? TASK_ORDER.length : index;
}

function taskColor(task: string): string {
    return TASK_COLORS[task] ?? "var(--muted)";
}

function taskLabel(task: string): string {
    return t(`usage.task.${task}`);
}

function parseMonth(month: string): Date | null {
    const [year, monthNumber] = month.split("-").map(Number);
    if (!year || !monthNumber) return null;
    return new Date(Date.UTC(year, monthNumber - 1, 1));
}

function formatMonth(month: string): string {
    const date = parseMonth(month);
    if (!date) return month;
    return new Intl.DateTimeFormat(language.value, {
        month: "long",
        year: "numeric",
        timeZone: "UTC",
    }).format(date);
}

function formatAxisMonth(month: string): string {
    const date = parseMonth(month);
    if (!date) return month;
    return new Intl.DateTimeFormat(language.value, {
        month: "short",
        year: "2-digit",
        timeZone: "UTC",
    }).format(date);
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

.usage-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.8rem;
}

.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0;
}

.retry {
    background: none;
    border: none;
    padding: 0;
    font: inherit;
    font-size: 0.78rem;
    color: var(--hz-2);
    text-decoration: underline;
    text-underline-offset: 0.15em;
    cursor: pointer;

    &:hover {
        filter: brightness(1.15);
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
    line-height: 1.45;
}

.state {
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
}

.empty-note {
    margin: 0;
    padding: 0.85rem 0.9rem;
    border: 1px dashed var(--border);
    border-radius: 0.75rem;
    color: var(--muted);
    font-size: 0.82rem;
    line-height: 1.45;
    text-align: center;
}

.sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
    border: 0;
}

.cards {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.8rem;

    @media all and (max-width: variables.$s) {
        grid-template-columns: 1fr;
    }
}

.card {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
    padding: 0.95rem 1rem 0.85rem;
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--bg);
    min-width: 0;
}

.card-head {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    color: var(--muted);
}

.metric-icon {
    width: 0.95rem;
    height: 0.95rem;
    flex-shrink: 0;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;

    &.tokens {
        color: var(--hz-3);
    }

    &.spend {
        color: var(--hz-2);
    }
}

.metric-label {
    font-size: 0.78rem;
    line-height: 1.2;
}

.metric-value {
    color: var(--text);
    font-size: clamp(2rem, 4vw, 2.5rem);
    font-weight: 600;
    line-height: 1;
    letter-spacing: -0.025em;
    font-variant-numeric: tabular-nums;

    &.no-data {
        color: var(--muted);
    }
}

.metric-note {
    color: var(--muted);
    font-size: 0.78rem;
    line-height: 1.4;
    margin: 0;
}

.plot {
    margin-top: auto;
    padding-top: 0.6rem;
}

.bars {
    display: flex;
    align-items: stretch;
    gap: 0.3rem;
    height: 5.25rem;
    position: relative;

    &::after {
        content: "";
        position: absolute;
        left: 0;
        right: 0;
        bottom: 0;
        height: 1px;
        background: var(--border);
    }
}

.slot-tip {
    flex: 1 1 0;
    min-width: 0;
}

.slot {
    display: flex;
    align-items: flex-end;
    width: 100%;
    height: 100%;
    cursor: default;

    &:hover .bar,
    &:focus-visible .bar {
        filter: brightness(1.12);
    }
}

.bar-area {
    display: flex;
    align-items: flex-end;
    justify-content: center;
    width: 100%;
    height: 100%;
}

.bar {
    display: flex;
    flex-direction: column-reverse;
    width: 100%;
    min-height: 2px;
    border-radius: 0.18rem 0.18rem 0 0;
    overflow: hidden;
    transition: filter 0.15s ease-out;
}

.seg {
    display: block;
    flex-basis: 0;
    min-height: 1px;
    width: 100%;
}

.zero {
    display: block;
    width: 100%;
    height: 2px;
    border-radius: 1px;
    background: color-mix(in oklab, var(--border) 85%, transparent);
}

.axis {
    display: flex;
    justify-content: space-between;
    gap: 0.5rem;
    margin-top: 0.5rem;
    color: var(--muted);
    font-size: 0.68rem;
    line-height: 1.2;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
}

.legend {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem 0.9rem;
}

.legend-item {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.72rem;
    color: var(--muted);

    .swatch {
        width: 0.55rem;
        height: 0.55rem;
        flex-shrink: 0;
        border-radius: 0.15rem;
    }
}

.section-title {
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--text);
    margin: 0;
}

.provider-section {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
}

.provider-list {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--bg);
}

.provider-row {
    display: flex;
    align-items: center;
    gap: 1rem;
    padding: 0.8rem 1rem;
    border-bottom: 1px solid var(--border);

    &:last-child {
        border-bottom: none;
    }

    @media all and (max-width: variables.$s) {
        flex-direction: column;
        align-items: stretch;
        gap: 0.7rem;
    }
}

.provider-identity {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    flex: 1 1 auto;
    min-width: 0;

    .swatch {
        width: 0.65rem;
        height: 0.65rem;
        flex-shrink: 0;
        border-radius: 0.15rem;
    }
}

.provider-text {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;

    .provider-name {
        color: var(--text);
        font-size: 0.9rem;
        font-weight: 600;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .months {
        color: var(--muted);
        font-size: 0.72rem;
    }
}

.provider-figures {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr);
    gap: 0.9rem;
    flex: 0 0 55%;

    @media all and (max-width: variables.$s) {
        flex-basis: auto;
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
    font-size: 0.68rem;
    letter-spacing: 0.03em;
}

.figure-value {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.35rem;
    color: var(--text);
    font-size: 0.85rem;
    font-variant-numeric: tabular-nums;
}

.figure-missing {
    align-self: flex-start;
    background: none;
    border: none;
    border-bottom: 1px dotted var(--border);
    padding: 0 0 0.1rem;
    font: inherit;
    font-size: 0.78rem;
    color: var(--muted);
    cursor: help;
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

// Loading skeleton: same card geometry as the loaded state.
.skeleton-card {
    pointer-events: none;
}

.sk {
    display: block;
    border-radius: 0.25rem;
    background: color-mix(in oklab, var(--muted) 14%, transparent);

    @media (prefers-reduced-motion: no-preference) {
        animation: skeleton-pulse 1.6s ease-in-out infinite;
    }
}

.sk-label {
    width: 6.5rem;
    height: 0.7rem;
}

.sk-value {
    width: 9rem;
    height: 2.1rem;
    border-radius: 0.4rem;
}

.sk-bars {
    display: flex;
    align-items: flex-end;
    gap: 0.3rem;
    height: 5.25rem;
    padding-top: 0.6rem;
}

.sk-bar {
    flex: 1;
    border-radius: 0.18rem 0.18rem 0 0;
}

.sk-axis {
    display: flex;
    justify-content: space-between;
    margin-top: 0.5rem;
}

.sk-axis-label {
    width: 2.5rem;
    height: 0.55rem;
}

.skeleton-list {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    padding: 0.9rem 1rem;
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--bg);
    pointer-events: none;
}

.sk-section-title {
    width: 5rem;
    height: 0.7rem;
}

.sk-provider {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
}

.sk-provider-name {
    width: 8rem;
    height: 0.85rem;
}

.sk-figure {
    width: 5rem;
    height: 0.85rem;
}

@keyframes skeleton-pulse {
    0%,
    100% {
        opacity: 0.4;
    }
    50% {
        opacity: 0.9;
    }
}
</style>
