<template>
    <div class="admin">
        <h3 class="block-title">{{ t("settings.providers") }}</h3>
        <p class="intro">{{ t("settings.adminIntro") }}</p>
        <ProviderConfigForm ref="form" />
        <StatusNote :message="saveError || null" />
        <div class="commit">
            <p class="note">{{ t("settings.adminNote") }}</p>
            <button
                class="btn btn-primary"
                :class="{ pulse: dirty }"
                type="button"
                :disabled="saving || !dirty"
                @click="save"
            >
                {{ saving ? t("settings.saving") : t("settings.save") }}
            </button>
        </div>

        <PricingSection />
        <MemoryRunsSection />
        <TaskRunsSection />

        <h3 class="block-title whitelist-title">{{ t("settings.whitelist") }}</h3>
        <p class="hint">{{ t("settings.whitelistNote") }}</p>
        <form class="invite" @submit.prevent="invite">
            <input v-model="email" type="email" :placeholder="t('settings.invitePlaceholder')" autocomplete="off" />
            <button type="submit" class="btn btn-secondary" :disabled="busy || !email">
                {{ t("settings.invite") }}
            </button>
        </form>
        <div v-if="inviteUrl" class="invite-result">
            <p class="hint">{{ t("settings.inviteUrlNote").replace("{email}", inviteEmail) }}</p>
            <div class="invite-url">
                <input
                    :value="inviteUrl"
                    type="text"
                    readonly
                    :aria-label="t('settings.inviteLink')"
                    @focus="selectInviteUrl"
                />
                <button type="button" class="btn btn-secondary" @click="copyInviteUrl">
                    {{ t("settings.copyInviteUrl") }}
                </button>
            </div>
        </div>
        <ul class="whitelist">
            <li v-for="entry in whitelist" :key="entry">
                <span class="email">{{ entry }}</span>
                <span class="row-actions">
                    <button class="btn btn-tertiary" :disabled="busy" @click="reinvite(entry)">
                        {{ t("settings.reinvite") }}
                    </button>
                    <button class="btn btn-tertiary" :disabled="busy" @click="removeEntry(entry)">
                        {{ t("page.removeKey") }}
                    </button>
                </span>
            </li>
            <li v-if="whitelist.length === 0" class="hint">{{ t("settings.whitelistEmpty") }}</li>
        </ul>
        <StatusNote :message="listError ? t('settings.whitelistLoadFailed') : null" />
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { toastError, toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import { applyInstanceSettings, loadUserSettings, useSettings } from "@/features/settings/api/userSettings";
import * as adminApi from "@/features/admin/api/admin";
import { updateSettings } from "@/features/admin/api/settings";
import ProviderConfigForm from "./ProviderConfigForm.vue";
import PricingSection from "./PricingSection.vue";
import MemoryRunsSection from "./MemoryRunsSection.vue";
import TaskRunsSection from "./TaskRunsSection.vue";
import type { ProviderConfigSnapshot } from "./ProviderConfigForm.vue";

const { effort, provider } = useSettings();

// Admin-only settings: instance provider configuration (shared form with the
// welcome flow) and whitelist management (one-time invites).
const form = ref<InstanceType<typeof ProviderConfigForm> | null>(null);
const saving = ref(false);
const saveError = ref("");

// The form owns editing state; it reports whether anything differs from what
// is persisted, so the Save button can show "Save changes" — silently losing
// edits because the button was missed is the failure this guards against.
const dirty = computed(() => form.value?.dirty ?? false);

// A reload with unsaved edits loses them; the browser confirms first.
function onBeforeUnload(event: BeforeUnloadEvent): void {
    if (dirty.value) event.preventDefault();
}

watch(dirty, (value) => {
    if (value) window.addEventListener("beforeunload", onBeforeUnload);
    else window.removeEventListener("beforeunload", onBeforeUnload);
});
onUnmounted(() => window.removeEventListener("beforeunload", onBeforeUnload));

const whitelist = ref<string[]>([]);
const email = ref("");
const busy = ref(false);
const listError = ref(false);
// Show-once: kept in component memory only, so a reload cannot reconstruct it.
const inviteUrl = ref("");
const inviteEmail = ref("");

onMounted(async () => {
    try {
        whitelist.value = await adminApi.listWhitelist();
    } catch {
        listError.value = true;
    }
});

async function save(): Promise<void> {
    const snapshot: ProviderConfigSnapshot | null = form.value?.submit() ?? null;
    if (!snapshot) return;
    saving.value = true;
    saveError.value = "";
    // Seed the shared pair from the current provider's pre-selected default,
    // else the first provider that has one.
    const seeded =
        snapshot.providers.find((p) => p.provider === provider.value && p.default_model) ??
        snapshot.providers.find((p) => p.default_model);
    const defaultModel = seeded?.default_model
        ? { provider: seeded.provider, model: seeded.default_model, effort: effort.value || null }
        : null;
    try {
        await updateSettings({
            providers: snapshot.providers,
            default_model: defaultModel,
            web_search: snapshot.web_search,
        });
        // The saved document is the instance state: reflect it without a GET.
        applyInstanceSettings({ default_model: defaultModel, providers: snapshot.providers });
        // The admin's own settings resolve to the default they just chose.
        await loadUserSettings().catch(() => undefined);
        // The snapshot on screen is now the persisted state.
        form.value?.markSaved();
        toastSuccess("settings.saved");
    } catch {
        saveError.value = t("settings.saveFailed");
    } finally {
        saving.value = false;
    }
}

async function invite(): Promise<void> {
    const value = email.value.trim().toLowerCase();
    if (!value) return;
    if (!(await issueInvite(value))) return;
    email.value = "";
}

async function reinvite(entry: string): Promise<void> {
    await issueInvite(entry);
}

async function issueInvite(address: string): Promise<boolean> {
    busy.value = true;
    try {
        const { invite_token } = await adminApi.invite(address);
        const url = new URL("/signup", window.location.origin);
        url.searchParams.set("token", invite_token);
        inviteUrl.value = url.toString();
        inviteEmail.value = address;
        if (!whitelist.value.includes(address)) {
            whitelist.value = [...whitelist.value, address];
        }
        return true;
    } catch {
        toastError("settings.inviteFailed");
        return false;
    } finally {
        busy.value = false;
    }
}

function selectInviteUrl(event: FocusEvent): void {
    (event.target as HTMLInputElement).select();
}

async function copyInviteUrl(): Promise<void> {
    if (!inviteUrl.value) return;
    try {
        await navigator.clipboard.writeText(inviteUrl.value);
        toastSuccess("settings.inviteUrlCopied");
    } catch {
        toastError("settings.inviteUrlCopyFailed");
    }
}

async function removeEntry(entry: string): Promise<void> {
    busy.value = true;
    try {
        await adminApi.removeWhitelisted(entry);
        whitelist.value = whitelist.value.filter((e) => e !== entry);
        if (inviteEmail.value === entry) {
            inviteUrl.value = "";
            inviteEmail.value = "";
        }
    } catch {
        toastError("settings.whitelistRemoveFailed");
    } finally {
        busy.value = false;
    }
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.intro {
    color: var(--muted);
    margin: 0 0 0.6rem;
    font-size: 0.85rem;
    line-height: 1.5;
    max-width: 62ch;
}

.whitelist-title {
    margin-top: 1.2rem;
}

.commit {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 1rem;
    margin-top: 0.6rem;

    .note {
        color: var(--muted);
        font-size: 0.8rem;
        line-height: 1.45;
        margin: 0;
    }

    .btn {
        margin-left: auto;
        padding-inline: 1.2rem;
    }

    // Draws the eye to the pending save without any color outside the ramp.
    .pulse {
        animation: save-pulse 1.2s ease-in-out infinite;
    }
}

@keyframes save-pulse {
    0%,
    100% {
        opacity: 1;
    }
    50% {
        opacity: 0.65;
    }
}

.invite {
    display: flex;
    gap: 0.5rem;
    margin: 0.5rem 0 0.6rem;

    input {
        flex: 1;
        background: var(--bg);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.55rem 0.7rem;
        font: inherit;
        outline: none;

        &:focus {
            border-color: var(--accent);
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }

    // Input gets a full row, the button drops below on phones
    @media all and (max-width: variables.$s) {
        flex-wrap: wrap;

        input {
            flex: 1 0 100%;
        }
    }
}

.invite-result {
    margin: 0 0 0.8rem;

    .invite-url {
        display: flex;
        gap: 0.5rem;
        margin-top: 0.35rem;

        input {
            flex: 1;
            min-width: 0;
            background: var(--bg);
            border: 1px solid var(--border);
            color: var(--text);
            padding: 0.55rem 0.7rem;
            font: inherit;
            font-size: 0.85rem;
            outline: none;
        }

        @media all and (max-width: variables.$s) {
            flex-wrap: wrap;

            input {
                flex: 1 0 100%;
                font-size: 1rem;
            }
        }
    }
}

.whitelist {
    list-style: none;
    margin: 0;
    padding: 0;

    li {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 1rem;
        padding: 0.55rem 0.2rem;
        border-bottom: 1px solid var(--border);
        font-size: 0.9rem;

        .email {
            overflow-wrap: anywhere;
        }

        .row-actions {
            display: flex;
            align-items: center;
            justify-content: flex-end;
            flex-wrap: wrap;
            gap: 0.25rem;
            flex-shrink: 0;
        }
    }
}

.hint {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
}
</style>
