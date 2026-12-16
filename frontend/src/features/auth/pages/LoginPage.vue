<template>
    <AuthLayout :headline="t('auth.title')" :subtitle="t('auth.subtitle')">
        <form class="auth-form" @submit.prevent="submit">
            <label class="field">
                <span>{{ t("auth.email") }}</span>
                <input v-model="email" type="email" required autocomplete="email" />
            </label>

            <template v-if="mode === 'login'">
                <div class="field">
                    <div class="field-head">
                        <label for="login-password">{{ t("auth.password") }}</label>
                        <button class="btn btn-link" type="button" @click="mode = 'forgot'">
                            {{ t("auth.forgot") }}
                        </button>
                    </div>
                    <input
                        id="login-password"
                        v-model="password"
                        type="password"
                        required
                        autocomplete="current-password"
                    />
                </div>

                <StatusNote :message="error ? t(error) : null" />

                <button class="btn btn-primary" type="submit" :disabled="busy">
                    {{ busy ? t("auth.signingIn") : t("auth.login") }}
                </button>
                <button class="btn btn-link center" type="button" @click="router.push('/signup')">
                    {{ t("auth.signup") }}
                </button>
            </template>

            <template v-else>
                <p v-if="forgotSent" class="note">{{ t("auth.forgotSent") }}</p>
                <StatusNote v-else :message="error ? t(error) : null" />

                <button class="btn btn-primary" type="submit" :disabled="busy">
                    {{ busy ? t("auth.sending") : t("auth.forgotSend") }}
                </button>
                <button class="btn btn-link center" type="button" @click="backToLogin">
                    {{ t("auth.backToLogin") }}
                </button>
            </template>
        </form>

        <p class="legal">{{ t("auth.legal") }}</p>
    </AuthLayout>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { requestVoid, ApiError } from "@/shared/utils";
import StatusNote from "@/shared/components/StatusNote.vue";
import AuthLayout from "@/features/auth/components/AuthLayout.vue";
import { useAuth } from "@/features/auth/composables/useAuth";

const { login } = useAuth();
const router = useRouter();

const mode = ref<"login" | "forgot">("login");
const email = ref("");
const password = ref("");
const busy = ref(false);
// Errors are i18n keys, rendered through t() — the ChatPage error pattern.
const error = ref<string | null>(null);
const forgotSent = ref(false);

function backToLogin(): void {
    mode.value = "login";
    forgotSent.value = false;
    error.value = null;
}

async function submit(): Promise<void> {
    busy.value = true;
    error.value = null;

    try {
        if (mode.value === "forgot") {
            await requestForgot(email.value);
            forgotSent.value = true;
        } else {
            await login(email.value, password.value);
            // The router guard sends admins without keys to /welcome.
            await router.push("/");
        }
    } catch (e) {
        error.value = e instanceof ApiError && e.status === 429 ? "auth.rateLimited" : "auth.errorInvalid";
    } finally {
        busy.value = false;
    }
}

async function requestForgot(email: string): Promise<void> {
    await requestVoid("/auth/forgot-password", { method: "POST", body: JSON.stringify({ email }) });
}
</script>
