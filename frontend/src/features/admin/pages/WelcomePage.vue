<template>
    <main class="welcome-page">
        <div class="col">
            <h1 class="brand">{{ t("welcome.title") }}</h1>
            <p class="intro">{{ t("welcome.intro") }}</p>

            <ProviderConfigForm ref="form" />

            <p class="note">{{ t("welcome.keyNote") }}</p>
            <p v-if="saveError" role="alert" class="note error">{{ saveError }}</p>

            <div class="actions">
                <button class="ghost" @click="skip">{{ t("welcome.skip") }}</button>
                <button class="primary" :disabled="saving" @click="enter">
                    {{ t("welcome.enter") }}
                </button>
            </div>
        </div>
    </main>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { applyInstanceSettings, dismissWelcome, useSettings } from "@/shared/config/settings";
import { updateSettings } from "@/features/admin/api/settings";
import ProviderConfigForm from "@/features/admin/components/settings/ProviderConfigForm.vue";
import type { ProviderConfigSnapshot } from "@/features/admin/components/settings/ProviderConfigForm.vue";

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
    min-height: 100vh;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 2rem 1rem;

    h1 {
        font-size: 2.5rem;
    }
}

.col {
    width: 40rem;
    max-width: 100%;
    display: flex;
    flex-direction: column;
    gap: 1.1rem;
}

.title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2rem;
    margin: 0;

    .glyph {
        color: var(--accent);
        margin-right: 0.4rem;
    }
}

.intro {
    color: var(--muted);
    margin: 0;
    font-size: 0.9rem;
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;

    &.error {
        color: var(--danger, #e05252);
    }
}

.actions {
    display: flex;
    justify-content: space-between;
    margin-top: 0.4rem;
}

.primary {
    background: var(--accent);
    border: none;
    color: var(--text);
    padding: 0.55rem 0.9rem;
    font: inherit;
    cursor: pointer;

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.ghost {
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
    padding: 0.55rem 0;
}
</style>
