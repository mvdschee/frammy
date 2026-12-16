<template>
    <AuthLayout :headline="t('setup.headline')" :subtitle="t('setup.tagline')">
        <form class="auth-form" @submit.prevent="submit">
            <label class="field">
                <span>{{ t("auth.name") }}</span>
                <input v-model="name" type="text" autocomplete="name" />
            </label>
            <label class="field">
                <span>{{ t("auth.email") }}</span>
                <input v-model="email" type="email" required autocomplete="email" />
            </label>
            <label class="field">
                <span>{{ t("auth.password") }}</span>
                <input v-model="password" type="password" required minlength="8" autocomplete="new-password" />
            </label>
            <label class="field">
                <span>{{ t("setup.confirm") }}</span>
                <input v-model="confirm" type="password" required autocomplete="new-password" />
            </label>

            <StatusNote :message="error ? t(error) : null" />

            <button class="btn btn-primary" type="submit" :disabled="busy">{{ t("setup.create") }}</button>
        </form>
    </AuthLayout>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { ApiError } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import AuthLayout from "@/features/auth/components/AuthLayout.vue";
import { useAuth } from "@/features/auth/composables/useAuth";

const { login, updateName } = useAuth();
const router = useRouter();

const name = ref("");
const email = ref("");
const password = ref("");
const confirm = ref("");
const busy = ref(false);
// Errors are i18n keys, rendered through t() — the ChatPage error pattern.
const error = ref<string | null>(null);

async function submit(): Promise<void> {
    if (password.value !== confirm.value) {
        error.value = "setup.errorMismatch";
        return;
    }

    busy.value = true;
    error.value = null;

    try {
        // login() creates the admin account on an empty users table; the
        // account itself is created nameless, so the name is patched on
        // right after. From here the router guard continues into /welcome.
        await login(email.value, password.value);
        if (name.value.trim()) await updateName(name.value.trim());
        await router.push("/");
    } catch (e) {
        error.value = e instanceof ApiError && e.status === 429 ? "auth.rateLimited" : "auth.errorInvalid";
    } finally {
        busy.value = false;
    }
}
</script>
