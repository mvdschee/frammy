<template>
    <section class="memory-runs">
        <h3 class="block-title">{{ t("settings.memoriesAdminTitle") }}</h3>
        <p class="hint">{{ t("settings.memoriesAdminHint") }}</p>
        <div class="run-row">
            <button class="btn btn-secondary" type="button" :disabled="running || starting" @click="run">
                {{ running ? t("settings.memoriesRunning") : t("settings.memoriesRunNow") }}
            </button>
        </div>
        <ul class="accounts">
            <li v-for="account in accounts" :key="account.user_id">
                <span class="email">{{ account.email }}</span>
                <span class="status" :class="{ failed: Boolean(account.last_error) }">
                    {{ accountLine(account) }}
                </span>
            </li>
            <li v-if="accounts.length === 0" class="hint">{{ t("settings.memoriesAdminEmpty") }}</li>
        </ul>
        <StatusNote :message="error ? t(error) : null" />
    </section>
</template>

<script lang="ts" setup>
import { onMounted, onUnmounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { ApiError, formatDateTime } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import { toastSuccess } from "@/shared/composables/useToast";
import * as adminApi from "@/features/admin/api/admin";
import type { AdminMemoryRunDto } from "@/features/admin/api/admin";

// Admin-triggered background memory extraction: one pass over every account,
// one at a time. The list polls while a pass is running so results land as
// each account finishes (the server records last attempt/success/error).
const POLL_MS = 3000;

const accounts = ref<AdminMemoryRunDto[]>([]);
const running = ref(false);
const starting = ref(false);
const error = ref<string | null>(null);
let pollTimer: number | null = null;

const language = useLang();

onMounted(() => {
    void load();
});
onUnmounted(stopPoll);

async function load(): Promise<void> {
    try {
        const status = await adminApi.memoryRunsAdmin();
        accounts.value = status.accounts;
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

function accountLine(account: AdminMemoryRunDto): string {
    if (!account.last_attempt_at) return t("settings.memoriesAccountNever");
    const time = formatDateTime(account.last_attempt_at, language.value);
    if (account.last_error) {
        return t("settings.memoriesAccountFailed").replace("{time}", time).replace("{error}", account.last_error);
    }
    return t("settings.memoriesAccountOk").replace("{time}", time);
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

.accounts {
    list-style: none;
    margin: 0;
    padding: 0;

    li {
        display: flex;
        flex-wrap: wrap;
        justify-content: space-between;
        align-items: baseline;
        gap: 0.5rem;
        padding: 0.55rem 0.2rem;
        border-bottom: 1px solid var(--border);
        font-size: 0.9rem;
    }

    .email {
        overflow-wrap: anywhere;
    }

    .status {
        color: var(--muted);
        font-size: 0.8rem;
        overflow-wrap: anywhere;

        &.failed {
            color: var(--hz-2);
        }
    }
}
</style>
