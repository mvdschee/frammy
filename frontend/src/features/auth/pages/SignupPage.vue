<template>
    <AuthLayout :headline="t('signup.headline')" :subtitle="t('signup.tagline')">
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
                <span>{{ t("signup.confirm") }}</span>
                <input v-model="confirm" type="password" required autocomplete="new-password" />
            </label>

            <StatusNote :message="error ? t(error) : null" />

            <button class="btn btn-primary" type="submit" :disabled="busy">{{ t("signup.create") }}</button>
            <button class="btn btn-link center" type="button" @click="router.push('/login')">
                {{ t("auth.backToLogin") }}
            </button>
        </form>

        <p class="note">{{ t("signup.note") }}</p>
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

const { register } = useAuth();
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
        error.value = "signup.errorMismatch";
        return;
    }

    busy.value = true;
    error.value = null;

    try {
        // The whitelist check lives server-side: a non-invited email is
        // refused generically, and a successful signup consumes the invite.
        await register(email.value, password.value, name.value.trim() || undefined);
        await router.push("/");
    } catch (e) {
        error.value = e instanceof ApiError && e.status === 429 ? "auth.rateLimited" : "auth.errorSignup";
    } finally {
        busy.value = false;
    }
}
</script>
