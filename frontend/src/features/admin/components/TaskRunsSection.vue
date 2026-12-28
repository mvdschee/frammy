<template>
    <section class="task-runs">
        <h3 class="block-title">{{ t("settings.tasksTitle") }}</h3>
        <p class="hint">{{ t("settings.tasksHint") }}</p>

        <ul class="tasks">
            <li v-for="tick in ticks" :key="tick.name">
                <span class="name">{{ taskLabel(tick.name) }}</span>
                <span class="status" :class="{ failed: Boolean(tick.last_error) }">
                    {{ tickLine(tick) }}
                </span>
            </li>
        </ul>

        <ol class="log">
            <li
                v-for="run in runs"
                :key="`${run.ran_at}-${run.user_id}-${run.detail}`"
                :class="{ failed: Boolean(run.error) }"
            >
                <time class="time">{{ formatDateTime(run.ran_at, language) }}</time>
                <span class="name">{{ taskLabel(run.task) }}</span>
                <span class="email">{{ run.email }}</span>
                <span class="detail">{{ run.detail ?? "" }}</span>
                <span class="result">
                    {{
                        run.error
                            ? t("settings.tasksRunFailed").replace("{error}", run.error)
                            : t("settings.tasksRunOk")
                    }}
                </span>
            </li>
            <li v-if="runs.length === 0" class="hint">{{ t("settings.tasksLogEmpty") }}</li>
        </ol>
        <StatusNote :message="error ? t(error) : null" />
    </section>
</template>

<script lang="ts" setup>
import { onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { formatDateTime } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import * as adminApi from "@/features/admin/api/admin";
import type { TaskRunDto, TaskTickDto } from "@/features/admin/api/admin";

// Admin log of the background jobs: one status line per job (when it last
// ticked and whether that tick failed) and the newest per-account runs,
// newest first. Loaded once per panel open; the server keeps the history.
const ticks = ref<TaskTickDto[]>([]);
const runs = ref<TaskRunDto[]>([]);
const error = ref<string | null>(null);

const language = useLang();

const taskLabels: Record<string, string> = {
    compaction: "settings.tasksNameCompaction",
    memory_extraction: "settings.tasksNameMemoryExtraction",
    purge: "settings.tasksNamePurge",
    stream_sweep: "settings.tasksNameStreamSweep",
};

onMounted(async () => {
    try {
        const status = await adminApi.taskRunsAdmin();
        ticks.value = status.ticks;
        runs.value = status.runs;
    } catch {
        error.value = "settings.tasksLoadFailed";
    }
});

function taskLabel(name: string): string {
    const key = taskLabels[name];
    return key ? t(key) : name;
}

function tickLine(tick: TaskTickDto): string {
    if (tick.last_error) {
        const time = tick.last_finished_at ? formatDateTime(tick.last_finished_at, language) : "";
        return t("settings.tasksTickFailed").replace("{time}", time).replace("{error}", tick.last_error);
    }
    if (!tick.last_finished_at) return t("settings.tasksNever");
    return t("settings.tasksLastTick").replace("{time}", formatDateTime(tick.last_finished_at, language));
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
    margin: 0;
}

.tasks {
    list-style: none;
    margin: 0.5rem 0 0;
    padding: 0;

    li {
        display: flex;
        flex-wrap: wrap;
        justify-content: space-between;
        align-items: baseline;
        gap: 0.5rem;
        padding: 0.4rem 0.2rem;
        border-bottom: 1px solid var(--border);
        font-size: 0.9rem;
    }

    .status {
        color: var(--muted);
        font-size: 0.8rem;
        overflow-wrap: anywhere;

        &.failed {
            color: var(--danger);
        }
    }
}

.log {
    list-style: none;
    margin: 0.8rem 0 0;
    padding: 0;
    font-family: var(--font-mono);
    font-size: 0.78rem;

    li {
        display: grid;
        grid-template-columns: 9.5rem 8.5rem minmax(10rem, auto) 1fr auto;
        gap: 0.75rem;
        align-items: baseline;
        padding: 0.35rem 0.2rem;
        border-bottom: 1px solid var(--border);
        overflow-wrap: anywhere;

        .time,
        .detail {
            color: var(--muted);
        }

        .result {
            color: var(--muted);
            text-align: right;
        }

        &.failed .result {
            color: var(--danger);
        }
    }

    @media all and (max-width: variables.$s) {
        li {
            grid-template-columns: 1fr auto;

            .email,
            .detail {
                grid-column: 1 / -1;
            }
        }
    }
}
</style>
