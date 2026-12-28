<template>
    <section class="memory-runs">
        <h3 class="block-title">{{ t("settings.memoriesAdminTitle") }}</h3>
        <p class="hint">{{ t("settings.memoriesAdminHint") }}</p>
        <div class="run-row">
            <button class="btn btn-secondary" type="button" :disabled="running || starting" @click="run">
                {{ running ? t("settings.memoriesRunning") : t("settings.memoriesRunNow") }}
            </button>
        </div>
        <StatusNote :message="error ? t(error) : null" />
    </section>
</template>

<script lang="ts" setup>
import { onMounted, onUnmounted, ref } from "vue";
import { t } from "@/i18n";
import { ApiError } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import { toastSuccess } from "@/shared/composables/useToast";
import * as adminApi from "@/features/admin/api/admin";

// Admin-triggered background memory extraction: one pass over every account,
// one at a time. Only the trigger lives here; per-account results are in the
// background task log below. The status polls while a pass is running so
// the button re-enables when it finishes.
const POLL_MS = 3000;

const running = ref(false);
const starting = ref(false);
const error = ref<string | null>(null);
let pollTimer: number | null = null;

onMounted(() => {
    void load();
});
onUnmounted(stopPoll);

async function load(): Promise<void> {
    try {
        const status = await adminApi.memoryRunsAdmin();
        running.value = status.running;
        if (status.running) startPoll();
        else stopPoll();
    } catch {
        error.value = "settings.memoriesLoadFailed";
    }
}

function startPoll(): void {
    pollTimer ??= window.setInterval(() => void load(), POLL_MS);
}

function stopPoll(): void {
    if (pollTimer !== null) {
        window.clearInterval(pollTimer);
        pollTimer = null;
    }
}

async function run(): Promise<void> {
    starting.value = true;
    error.value = null;
    try {
        await adminApi.runMemories();
        running.value = true;
        startPoll();
        toastSuccess("settings.memoriesRunStarted");
        void load();
    } catch (e) {
        if (e instanceof ApiError && e.status === 409) {
            error.value = "settings.memoriesRunBusy";
            running.value = true;
            startPoll();
        } else {
            error.value = "settings.memoriesRunStartFailed";
        }
    } finally {
        starting.value = false;
    }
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

.run-row {
    margin: 0.5rem 0 0.6rem;
}
</style>
