<template>
    <main class="welcome-page">
        <Horizon class="backdrop" :depth="0.5" />

        <div class="content">
            <div class="brand">
                <img class="brand-mark" src="/logo.png" alt="" width="32" height="32" />
                <span class="brand-name">{{ t("app.title") }}</span>
            </div>

            <div class="welcome-body">
                <h1 class="headline">{{ t("welcome.title") }}</h1>
                <p class="subtitle">{{ t("welcome.intro") }}</p>

                <ProviderConfigForm ref="form" />

                <StatusNote class="key-note" :message="t('welcome.keyNote')" tone="warning" />
                <StatusNote :message="saveError || null" />

                <div class="actions">
                    <button class="btn btn-link" @click="skip">{{ t("welcome.skip") }}</button>
                    <button class="btn btn-primary" :disabled="saving" @click="enter">
                        {{ t("welcome.enter") }}
                    </button>
                </div>
            </div>
        </div>
    </main>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import StatusNote from "@/shared/components/StatusNote.vue";
import Horizon from "@/shared/components/Horizon.vue";
import { applyInstanceSettings, dismissWelcome, useSettings } from "@/features/settings/api/userSettings";
import { updateSettings } from "@/features/admin/api/settings";
import ProviderConfigForm from "@/features/admin/components/ProviderConfigForm.vue";
import type { ProviderConfigSnapshot } from "@/features/admin/components/ProviderConfigForm.vue";

// First-run wrapper around the shared provider config form: persists the
// snapshot as the instance configuration.
const form = ref<InstanceType<typeof ProviderConfigForm> | null>(null);
const saving = ref(false);
const saveError = ref("");
const { effort, provider } = useSettings();
const router = useRouter();

async function enter(): Promise<void> {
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
        // The dismissal is account state, so no device of this admin sees
        // the form again.
        await dismissWelcome();

        void router.push("/");
    } catch {
        saveError.value = t("welcome.saveFailed");
    } finally {
        saving.value = false;
    }
}

async function skip(): Promise<void> {
    try {
        await dismissWelcome();
    } catch {
        saveError.value = t("welcome.dismissFailed");
    }
    void router.push("/");
}
</script>

<style lang="scss" scoped>
.welcome-page {
    position: relative;
    min-height: var(--app-height, 100dvh);
    background: var(--bg);
}

.welcome-page > .backdrop {
    position: absolute;
    inset: 0;
}

.content {
    position: relative;
    min-height: var(--app-height, 100dvh);
    display: flex;
    flex-direction: column;
    padding: 1.6rem 2.4rem;
}

.brand {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    font-family: var(--display);
    font-size: 1.45rem;
    line-height: 1;
}

.brand-mark {
    width: 1.7rem;
    height: 1.7rem;
    border-radius: 0.45rem;
}

.brand-name {
    transform: translateY(-0.04em);
}

.welcome-body {
    flex: 1;
    width: 100%;
    max-width: 40rem;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    justify-content: center;
    padding: 1.5rem 0 4rem;

    :deep(.provider-form) {
        input[type="search"],
        select {
            background: var(--raised);
            border: 1px solid var(--border);
            border-radius: 0.5rem;
            color: var(--text);
            outline: none;
            transition:
                border-color 0.15s ease-out,
                box-shadow 0.15s ease-out;

            &:focus {
                border-color: var(--accent);
                box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 28%, transparent);
            }
        }
    }
}

.headline {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.5rem;
    line-height: 1.15;
    margin: 0 0 0.5rem;
}

.subtitle {
    color: var(--muted);
    font-size: 0.9rem;
    margin: 0 0 1.8rem;
}

.welcome-body > .key-note {
    margin-top: 1rem;
}

.actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 0.4rem;
}

@media all and (max-width: variables.$s) {
    .content {
        padding: 1.4rem 1.2rem;
    }

    .headline {
        font-size: 2.1rem;
    }
}
</style>
