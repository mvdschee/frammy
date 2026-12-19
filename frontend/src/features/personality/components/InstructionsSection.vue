<template>
    <section class="instructions">
        <h3 class="block-title">{{ t("settings.instructionsTitle") }}</h3>
        <p class="hint">{{ t("settings.personalisationHint") }}</p>

        <template v-if="!reviewing">
            <textarea
                v-model="draft"
                class="editor"
                rows="7"
                :placeholder="t('settings.instructionPlaceholder')"
            ></textarea>
            <div class="actions">
                <button class="btn btn-primary" type="button" :disabled="busy" @click="save">
                    {{ busy && saving ? t("page.saving") : t("page.saveKey") }}
                </button>
                <button class="btn btn-secondary" type="button" :disabled="busy" @click="gather">
                    {{ busy && !saving ? t("settings.gathering") : t("settings.gather") }}
                </button>
            </div>
            <p class="gather-hint">{{ t("settings.gatherHint") }}</p>
            <div v-if="gatherModel" class="gather-model">
                <ModelBadge
                    :provider="gatherModel.provider"
                    :model="gatherModel.model"
                    :label="t('settings.gatherModelLabel')"
                />
            </div>
        </template>

        <template v-else>
            <p class="hint">{{ t("settings.reviewing") }}</p>
            <p v-if="gatherModel" class="hint">
                <ModelBadge
                    :provider="gatherModel.provider"
                    :model="gatherModel.model"
                    :label="t('settings.proposedBy')"
                />
            </p>
            <LineDiff ref="diff" :rows="rows" />
            <div class="actions">
                <button class="btn btn-primary" type="button" :disabled="busy" @click="apply">
                    {{ t("settings.apply") }}
                </button>
                <button class="btn btn-tertiary" type="button" :disabled="busy" @click="backToEdit">
                    {{ t("settings.backToEdit") }}
                </button>
            </div>
        </template>

        <StatusNote :message="error ? t(error) : null" />
    </section>
</template>

<script lang="ts" setup>
// The account's personal instruction: written by hand, or revised by the
// gather flow — the model proposes a new instruction from the memory files,
// shown as a line diff for review before it is stored.
import { computed, onMounted, ref } from "vue";
import { t } from "@/i18n";
import { toErrorKey } from "@/shared/utils";
import { toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import ModelBadge from "@/shared/components/ModelBadge.vue";
import {
    applyUserSettings,
    localTasks,
    saveSystemInstruction,
    systemInstruction,
    useSettings,
} from "@/features/settings/api/userSettings";
import { getSettings, type SettingsDto } from "@/features/admin/api/settings";
import LineDiff from "@/shared/components/LineDiff.vue";
import { applyInstruction, gatherInstruction } from "../api/instruction";
import type { DiffRowDto } from "../api/instruction";

const draft = ref("");
const reviewing = ref(false);
const rows = ref<DiffRowDto[]>([]);
const diff = ref<InstanceType<typeof LineDiff> | null>(null);

const busy = ref(false);
// Errors are i18n keys, rendered through t() — the section error pattern.
const error = ref<string | null>(null);
const saving = ref(false);

// What a gather call uses right now, mirroring the server's resolution: the
// account's run-tasks-locally choice wins (the local provider's task model),
// else the default provider's task model, else the default model itself.
// Null when nothing usable is set (the call would fail with a message).
const { provider: defaultProvider, model: defaultModel } = useSettings();
const settings = ref<SettingsDto | null>(null);
const gatherModel = computed(() => {
    if (!defaultProvider.value || !defaultModel.value) return null;
    if (localTasks()) {
        const localTask = settings.value?.providers.find((p) => p.provider === "local")?.task_model;
        return localTask ? { provider: "local", model: localTask } : null;
    }
    const task = settings.value?.providers.find((p) => p.provider === defaultProvider.value)?.task_model;
    return { provider: defaultProvider.value, model: task ?? defaultModel.value };
});

onMounted(() => {
    draft.value = systemInstruction();
    void getSettings()
        .then((saved) => (settings.value = saved))
        .catch(() => (settings.value = null));
});

function mapError(e: unknown, fallback: string): void {
    error.value = toErrorKey(e, fallback);
}

// Persists the instruction as typed.
async function save(): Promise<void> {
    busy.value = true;
    saving.value = true;
    error.value = null;
    try {
        await saveSystemInstruction(draft.value);
        toastSuccess("settings.saved");
    } catch (e) {
        mapError(e, "settings.saveFailed");
    } finally {
        busy.value = false;
        saving.value = false;
    }
}

// Gathering saves the draft first, so the diff is against what is on screen.
async function gather(): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
        await saveSystemInstruction(draft.value);
        const result = await gatherInstruction();
        rows.value = result.rows;
        reviewing.value = true;
    } catch (e) {
        mapError(e, "settings.gatherFailed");
    } finally {
        busy.value = false;
    }
}

// Applies the composed proposal: stores the instruction and syncs the
// shared settings document.
async function apply(): Promise<void> {
    if (!diff.value) return;
    busy.value = true;
    error.value = null;
    try {
        const payload = diff.value.compose();
        const server = await applyInstruction(payload);
        applyUserSettings(server);
        draft.value = server.system_instruction ?? "";
        reviewing.value = false;
    } catch (e) {
        mapError(e, "settings.applyFailed");
    } finally {
        busy.value = false;
    }
}

function backToEdit(): void {
    reviewing.value = false;
    rows.value = [];
    error.value = null;
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.8rem;
}

.editor {
    width: 100%;
    max-width: 100%;
    min-height: 9rem;
    resize: vertical;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    line-height: 1.5;
    padding: 0.6rem 0.7rem;
    outline: none;

    &:focus {
        border-color: var(--accent);
    }

    // 16px on phones: iOS Safari zooms the viewport on focus otherwise
    @media all and (max-width: variables.$s) {
        font-size: 1rem;
    }
}

.actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem;
    margin-top: 0.8rem;
}

.gather-hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0.5rem 0 0;
}

.gather-model {
    display: flex;
    align-items: center;
    margin-top: 0.6rem;
}
</style>
