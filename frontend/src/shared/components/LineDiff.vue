<template>
    <div class="diff" :aria-label="t('settings.reviewLabel')">
        <div v-for="(row, index) in rows" :key="index" class="row" :class="row.status">
            <span v-if="row.status === 'same'" class="line">{{ row.old }}</span>

            <template v-else>
                <span class="line">{{ decisionOf(index) ? shownLine(row) : keptLine(row) }}</span>
                <span class="controls">
                    <button
                        class="choice accept"
                        type="button"
                        :class="{ chosen: decisionOf(index) }"
                        :aria-label="t('settings.acceptLine')"
                        :aria-pressed="decisionOf(index)"
                        @click="decide(index, true)"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M20 6L9 17l-5-5" />
                        </svg>
                    </button>
                    <button
                        class="choice reject"
                        type="button"
                        :class="{ chosen: !decisionOf(index) }"
                        :aria-label="t('settings.rejectLine')"
                        :aria-pressed="!decisionOf(index)"
                        @click="decide(index, false)"
                    >
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M18 6L6 18M6 6l12 12" />
                        </svg>
                    </button>
                </span>
            </template>
        </div>
    </div>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { t } from "@/i18n";

// One review row, structurally identical to the backend DiffRow (and the
// admin feature's DiffRowDto) — declared here so shared stays independent
// of any feature.
interface DiffRow {
    status: "same" | "added" | "removed" | "changed";
    old?: string | null;
    new?: string | null;
}

interface ComposedReview {
    instruction: string;
}

// The line-diff review for a gathered instruction proposal: context lines
// render as-is, every changed row carries accept/reject toggles and defaults
// to rejected (the proposal keeps the stored text until the user picks).
// `compose` turns the current decisions into the apply payload, including
// one feedback string per decision.
const props = defineProps<{ rows: DiffRow[] }>();

// Per changed row: true = adopt the proposal's side, false = keep the old.
const decisions = ref(new Map<number, boolean>());

function decisionOf(index: number): boolean {
    return decisions.value.get(index) ?? false;
}

function decide(index: number, accept: boolean): void {
    const next = new Map(decisions.value);
    next.set(index, accept);
    decisions.value = next;
}

// The proposal's line when accepted, the stored line when rejected.
function shownLine(row: DiffRow): string | null | undefined {
    return row.status === "removed" ? null : row.new;
}

function keptLine(row: DiffRow): string | null | undefined {
    return row.status === "added" ? null : row.old;
}

// Builds the apply payload from the current decisions: the instruction as
// composed from accepted lines.
function compose(): ComposedReview {
    const lines: string[] = [];

    props.rows.forEach((row, index) => {
        const keep = decisionOf(index);
        switch (row.status) {
            case "same":
                lines.push(row.old ?? "");
                break;
            case "added":
                if (keep) lines.push(row.new ?? "");
                break;
            case "removed":
                if (!keep) lines.push(row.old ?? "");
                break;
            case "changed":
                lines.push(keep ? (row.new ?? "") : (row.old ?? ""));
                break;
        }
    });

    return { instruction: lines.join("\n") };
}

defineExpose({ compose });
</script>

<style lang="scss" scoped>
.diff {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.82rem;
}

.row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.28rem 0.6rem;
    border-bottom: 1px solid var(--border);

    &:last-child {
        border-bottom: none;
    }

    .line {
        flex: 1;
        min-width: 0;
        overflow-wrap: anywhere;
        white-space: pre-wrap;
    }

    &.added {
        background: color-mix(in srgb, var(--hz-5) 14%, transparent);
    }

    &.removed,
    &.changed {
        background: color-mix(in srgb, var(--danger) 10%, transparent);
    }
}

.controls {
    display: flex;
    gap: 0.25rem;
    flex-shrink: 0;
}

.choice {
    display: grid;
    place-items: center;
    width: 1.6rem;
    height: 1.6rem;
    border: 1px solid var(--border);
    border-radius: 0.35rem;
    background: none;
    color: var(--muted);
    cursor: pointer;
    padding: 0;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    &.chosen.accept {
        color: var(--accent);
        border-color: var(--accent);
    }

    &.chosen.reject {
        color: var(--danger);
        border-color: var(--danger);
    }

    .icon {
        width: 0.8rem;
        height: 0.8rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2.5;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}
</style>
