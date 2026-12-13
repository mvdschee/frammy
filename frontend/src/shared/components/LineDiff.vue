<template>
    <div class="diff" :aria-label="t('settings.reviewLabel')">
        <template v-for="line in lines" :key="line.id">
            <button
                v-if="line.choice !== 'none'"
                type="button"
                class="row"
                :class="[line.kind, on(line.source) ? 'on' : 'off']"
                :aria-label="t(line.choice === 'accept' ? 'settings.acceptLine' : 'settings.rejectLine')"
                :aria-pressed="line.choice === 'toggle' ? on(line.source) : undefined"
                @click="pick(line)"
            >
                <span class="no">{{ line.oldNo ?? "" }}</span>
                <span class="no">{{ line.newNo ?? "" }}</span>
                <span class="sign">{{ line.kind === "add" ? "+" : "-" }}</span>
                <span class="line">{{ line.text }}</span>
            </button>
            <div v-else class="row same">
                <span class="no">{{ line.oldNo ?? "" }}</span>
                <span class="no">{{ line.newNo ?? "" }}</span>
                <span class="sign"></span>
                <span class="line">{{ line.text }}</span>
            </div>
        </template>
    </div>
</template>

<script lang="ts" setup>
import { computed, ref } from "vue";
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

// The line-diff review for a gathered instruction proposal, presented like
// an editor's git diff: a gutter with line numbers, +/- signs and tinted
// added/removed rows. Every changed row starts on the proposal's side
// (added lines in, removed lines out); clicking a line switches it to the
// stored side, clicking again switches it back. `compose` turns the current
// decisions into the apply payload.
const props = defineProps<{ rows: DiffRow[] }>();

// Per changed row: true = adopt the proposal's side, false = keep the old.
const decisions = ref(new Map<number, boolean>());

function on(index: number): boolean {
    return decisions.value.get(index) ?? true;
}

function decide(index: number, accept: boolean): void {
    const next = new Map(decisions.value);
    next.set(index, accept);
    decisions.value = next;
}

// A diff row renders as one or two gutter lines. `choice` says what a click
// means: for a changed pair the removed line keeps the old text and the
// added line takes the new one; a lone added/removed line toggles.
interface Line {
    id: number;
    source: number;
    kind: "same" | "add" | "del";
    oldNo: number | null;
    newNo: number | null;
    text: string;
    choice: "none" | "toggle" | "accept" | "reject";
}

const lines = computed<Line[]>(() => {
    const out: Line[] = [];
    let id = 0;
    let oldNo = 0;
    let newNo = 0;

    props.rows.forEach((row, index) => {
        switch (row.status) {
            case "same":
                oldNo++;
                newNo++;
                out.push({
                    id: id++,
                    source: index,
                    kind: "same",
                    oldNo,
                    newNo,
                    text: row.old ?? "",
                    choice: "none",
                });
                break;
            case "added":
                newNo++;
                out.push({
                    id: id++,
                    source: index,
                    kind: "add",
                    oldNo: null,
                    newNo,
                    text: row.new ?? "",
                    choice: "toggle",
                });
                break;
            case "removed":
                oldNo++;
                out.push({
                    id: id++,
                    source: index,
                    kind: "del",
                    oldNo,
                    newNo: null,
                    text: row.old ?? "",
                    choice: "toggle",
                });
                break;
            case "changed":
                oldNo++;
                out.push({
                    id: id++,
                    source: index,
                    kind: "del",
                    oldNo,
                    newNo: null,
                    text: row.old ?? "",
                    choice: "reject",
                });
                newNo++;
                out.push({
                    id: id++,
                    source: index,
                    kind: "add",
                    oldNo: null,
                    newNo,
                    text: row.new ?? "",
                    choice: "accept",
                });
                break;
        }
    });

    return out;
});

function pick(line: Line): void {
    if (line.choice === "accept") {
        decide(line.source, true);
    } else if (line.choice === "reject") {
        decide(line.source, false);
    } else {
        decide(line.source, !on(line.source));
    }
}

// Builds the apply payload from the current decisions: the instruction as
// composed from the accepted lines.
function compose(): ComposedReview {
    const lines: string[] = [];

    props.rows.forEach((row, index) => {
        const keep = on(index);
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
    background: var(--bg);
    font-family: var(--font-mono);
    font-size: 0.8rem;
    line-height: 1.5;
}

.row {
    display: flex;
    align-items: stretch;
    padding: 0.1rem 0;

    .no {
        width: 2.6rem;
        flex-shrink: 0;
        text-align: right;
        padding: 0 0.35rem;
        color: var(--muted);
        font-size: 0.7rem;
        align-self: center;
        user-select: none;
    }

    .sign {
        width: 1.1rem;
        flex-shrink: 0;
        text-align: center;
        user-select: none;
        color: var(--muted);
    }

    .line {
        flex: 1;
        min-width: 0;
        padding-right: 0.6rem;
        overflow-wrap: anywhere;
        white-space: pre-wrap;
    }

    &.add {
        background: color-mix(in srgb, #3fb950 10%, transparent);

        .sign {
            color: #3fb950;
        }
    }

    &.del {
        background: color-mix(in srgb, var(--danger) 9%, transparent);

        .sign {
            color: var(--danger);
        }
    }

    // The losing side of a decision: dimmed and struck through — the text
    // that will not end up in the instruction.
    &.add.off,
    &.del.on {
        background: none;

        .line {
            color: var(--muted);
            text-decoration: line-through;
        }

        .sign {
            color: var(--muted);
        }
    }
}

// Clickable changed lines: reset the button chrome so only the diff row shows
button.row {
    width: 100%;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    text-align: left;
    padding-top: 0.1rem;
    padding-bottom: 0.1rem;

    &:focus-visible {
        outline-offset: -2px;
    }

    &:hover {
        filter: brightness(1.35);
    }
}
</style>
