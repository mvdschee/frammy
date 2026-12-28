<template>
    <section class="task-runs">
        <h3 class="block-title">{{ t("settings.tasksTitle") }}</h3>
        <p class="hint">{{ t("settings.tasksHint") }}</p>

        <div class="console">
            <div class="console-top">
                <span class="console-lang">{{ t("settings.tasksLogLabel") }}</span>
                <button
                    class="console-reload"
                    :class="{ spinning: loading }"
                    type="button"
                    :disabled="loading"
                    :aria-label="t('settings.tasksRefresh')"
                    :title="t('settings.tasksRefresh')"
                    @click="load"
                >
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M21 12a9 9 0 1 1-2.64-6.36" />
                        <path d="M21 3v6h-6" />
                    </svg>
                </button>
            </div>
            <div class="console-scroll">
                <table class="log">
                    <thead>
                        <tr>
                            <th class="col-time">{{ t("settings.tasksColTime") }}</th>
                            <th class="col-task">{{ t("settings.tasksColTask") }}</th>
                            <th class="col-account">{{ t("settings.tasksColAccount") }}</th>
                            <th class="col-detail">{{ t("settings.tasksColDetail") }}</th>
                            <th class="col-result">{{ t("settings.tasksColResult") }}</th>
                        </tr>
                    </thead>
                    <tbody>
                        <tr
                            v-for="(run, index) in runs"
                            :key="`${run.ran_at}-${index}`"
                            :class="{ failed: Boolean(run.error) }"
                        >
                            <td class="time">{{ formatDateTime(run.ran_at, language) }}</td>
                            <td class="task">{{ taskLabel(run.task) }}</td>
                            <td class="account" :title="run.email">{{ run.email }}</td>
                            <td class="detail" :title="detailText(run)">{{ detailText(run) }}</td>
                            <td class="result">
                                {{ run.error ? t("settings.tasksFailed") : t("settings.tasksRunOk") }}
                            </td>
                        </tr>
                        <tr v-if="runs.length === 0">
                            <td class="empty" colspan="5">{{ t("settings.tasksLogEmpty") }}</td>
                        </tr>
                    </tbody>
                </table>
            </div>
        </div>

        <div class="trigger">
            <label for="task-trigger">{{ t("settings.tasksTriggerLabel") }}</label>
            <span class="select-wrap">
                <select id="task-trigger" v-model="selected" :disabled="triggering">
                    <option v-for="name in jobNames" :key="name" :value="name">{{ taskLabel(name) }}</option>
                </select>
                <svg class="chevron" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="m6 9 6 6 6-6" />
                </svg>
            </span>
            <button class="btn btn-secondary" type="button" :disabled="triggering" @click="trigger">
                {{ t("settings.tasksRun") }}
            </button>
        </div>
        <StatusNote :message="triggerError ? t(triggerError) : null" />

        <ul class="ticks">
            <li v-for="tick in ticks" :key="tick.name">
                <span class="name">{{ taskLabel(tick.name) }}</span>
                <span class="status" :class="{ failed: Boolean(tick.last_error) }">{{ tickLine(tick) }}</span>
            </li>
        </ul>
        <StatusNote :message="error ? t(error) : null" />
    </section>
</template>

<script lang="ts" setup>
import { onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { formatDateTime } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import { toastSuccess } from "@/shared/composables/useToast";
import * as adminApi from "@/features/admin/api/admin";
import type { TaskRunDto, TaskTickDto } from "@/features/admin/api/admin";

// Admin log of the background jobs: every job's per-account runs in one
// newest-first console, plus one line per job with its last tick (the only
// signal for jobs that have no account, like the stream sweep). Loaded on
// open and on reload; the server keeps the history.
const ticks = ref<TaskTickDto[]>([]);
const runs = ref<TaskRunDto[]>([]);
const loading = ref(false);
const error = ref<string | null>(null);

const language = useLang();

const taskLabels: Record<string, string> = {
    compaction: "settings.tasksNameCompaction",
    memory_extraction: "settings.tasksNameMemoryExtraction",
    purge: "settings.tasksNamePurge",
    stream_sweep: "settings.tasksNameStreamSweep",
};

const jobNames = Object.keys(taskLabels);
const selected = ref<string>(jobNames[0]);
const triggering = ref(false);
const triggerError = ref<string | null>(null);

onMounted(() => {
    void load();
});

async function load(): Promise<void> {
    loading.value = true;
    error.value = null;
    try {
        const status = await adminApi.taskRunsAdmin();
        ticks.value = status.ticks;
        runs.value = status.runs;
    } catch {
        error.value = "settings.tasksLoadFailed";
    } finally {
        loading.value = false;
    }
}

// Wakes the selected job's loop: its next pass starts now, or right after the
// pass already running. The run log and tick list show it when it happens;
// a pass can take a while, so the button does not wait for it.
async function trigger(): Promise<void> {
    triggering.value = true;
    triggerError.value = null;
    try {
        await adminApi.runTask(selected.value);
        toastSuccess("settings.tasksRunQueued");
        void load();
    } catch {
        triggerError.value = "settings.tasksRunFailed";
    } finally {
        triggering.value = false;
    }
}

function taskLabel(name: string): string {
    const key = taskLabels[name];
    return key ? t(key) : name;
}

function tickLine(tick: TaskTickDto): string {
    if (tick.last_error) {
        const time = tick.last_finished_at ? formatDateTime(tick.last_finished_at, language.value) : "";
        return t("settings.tasksTickFailed").replace("{time}", time).replace("{error}", tick.last_error);
    }
    if (!tick.last_finished_at) return t("settings.tasksNever");
    return t("settings.tasksLastTick").replace("{time}", formatDateTime(tick.last_finished_at, language.value));
}

// Console-style message: what ran, then why it failed when it did.
function detailText(run: TaskRunDto): string {
    const detail = run.detail ?? "";
    return run.error ? `${detail} — ${run.error}` : detail;
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 1.2rem 0 0.4rem;
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0 0 0.6rem;
    max-width: 62ch;
}

/* Same editor palette as the chat code blocks. */
.console {
    border: 1px solid var(--border, #383547);
    border-radius: 0.6rem;
    background: #1e1e1e;
    overflow: hidden;

    .console-top {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.75rem;
        padding: 0.45rem 0.6rem 0.3rem 0.9rem;
    }

    .console-lang {
        font-family: var(--font-mono, ui-monospace, monospace);
        font-size: 0.7rem;
        letter-spacing: 0.05em;
        text-transform: lowercase;
        color: #858585;
    }

    .console-reload {
        display: flex;
        color: #858585;
        background: none;
        border: none;
        padding: 0.25rem;
        border-radius: 0.25rem;
        cursor: pointer;

        svg {
            display: block;
            width: 1rem;
            height: 1rem;
            fill: none;
            stroke: currentColor;
            stroke-width: 2;
            stroke-linecap: round;
            stroke-linejoin: round;
        }

        &:hover:not(:disabled) {
            color: #cccccc;
            background: #2a2d2e;
        }

        &:disabled {
            cursor: default;
        }

        &.spinning svg {
            animation: spin 0.8s linear infinite;
        }
    }

    /* About twenty rows of room; the header stays put while the log moves. */
    .console-scroll {
        max-height: 33rem;
        overflow: auto;
    }
}

/* The trigger row: pick a job, wake its loop. */
.trigger {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0.8rem 0 0.2rem;

    label {
        font-size: 0.8rem;
        color: var(--muted);
    }

    select {
        background: var(--bg);
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        color: var(--text);
        /* Same vertical metrics as .btn, so the pair lines up. */
        padding: 0.55rem 1.9rem 0.55rem 0.9rem;
        font: inherit;
        width: 12rem;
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
    }

    /* The reset strips the native arrow; this one marks the dropdown. */
    .chevron {
        position: absolute;
        right: 0.7rem;
        top: 50%;
        translate: 0 -50%;
        width: 1rem;
        height: 1rem;
        pointer-events: none;
        color: var(--muted);
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

.select-wrap {
    position: relative;
    display: inline-flex;
}

@keyframes spin {
    to {
        transform: rotate(360deg);
    }
}

.log {
    width: 100%;
    min-width: 46rem;
    table-layout: fixed;
    border-collapse: collapse;
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 0.78rem;
    color: #d4d4d4;

    th {
        position: sticky;
        top: 0;
        z-index: 1;
        padding: 0.3rem 0.6rem 0.3rem 0;
        background: #1e1e1e;
        border-bottom: 1px solid #3a3a3a;
        color: #858585;
        font: inherit;
        font-weight: 400;
        text-align: left;
    }

    td {
        padding: 0.35rem 0.6rem 0.35rem 0;
        border-bottom: 1px solid #2a2a2a;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    th:first-child,
    td:first-child {
        padding-left: 0.9rem;
    }

    .col-time {
        width: 9.5rem;
    }

    .col-task {
        width: 9.5rem;
    }

    .col-account {
        width: 15rem;
    }

    .col-result {
        width: 5rem;
        padding-right: 0.9rem;
        text-align: right;
    }

    .time,
    .detail {
        color: #858585;
    }

    .result {
        color: #6a9955;
        text-align: right;
    }

    tr.failed .result {
        color: #d16969;
    }

    .empty {
        color: #858585;
    }
}

.ticks {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1.5rem;
    margin: 0.5rem 0 0;
    padding: 0;
    font-size: 0.78rem;

    li {
        display: flex;
        gap: 0.4rem;
    }

    .name {
        font-weight: 600;
    }

    .status {
        color: var(--muted);
        overflow-wrap: anywhere;

        &.failed {
            color: var(--danger);
        }
    }
}
</style>
