<template>
    <div class="login-page">
        <!-- Left: brand, headline, form card -->
        <section class="pane left">
            <h1 class="brand">{{ t("app.title") }}</h1>

            <div class="center">
                <p class="tagline">{{ t("app.tagline") }}</p>

                <form class="card" @submit.prevent="submit">
                    <label class="field">
                        <span>{{ t("auth.email") }}</span>
                        <input v-model="email" type="email" required autocomplete="email" />
                    </label>

                    <template v-if="mode === 'login'">
                        <label class="field">
                            <span>{{ t("auth.password") }}</span>
                            <input v-model="password" type="password" required autocomplete="current-password" />
                        </label>

                        <p v-if="error" role="alert" class="error">{{ t(error) }}</p>

                        <button class="primary" type="submit" :disabled="busy">
                            {{ busy ? t("auth.signingIn") : t("auth.login") }}
                        </button>
                        <button class="link" type="button" @click="mode = 'forgot'">
                            {{ t("auth.forgot") }}
                        </button>
                        <button class="link" type="button" @click="router.push('/signup')">
                            {{ t("auth.signup") }}
                        </button>
                    </template>

                    <template v-else>
                        <p v-if="forgotSent" class="note">{{ t("auth.forgotSent") }}</p>
                        <p v-else-if="error" role="alert" class="error">{{ t(error) }}</p>

                        <button class="primary" type="submit" :disabled="busy">
                            {{ busy ? t("auth.sending") : t("auth.forgotSend") }}
                        </button>
                        <button class="link" type="button" @click="backToLogin">
                            {{ t("auth.backToLogin") }}
                        </button>
                    </template>
                </form>

                <p class="legal">{{ t("auth.legal") }}</p>
            </div>
        </section>

        <!-- Right: the Horizon glow with a note on what this instance is. -->
        <aside class="pane right">
            <Horizon class="panel-glow" :depth="0.65">
                <div class="panel-copy">
                    <p class="panel-title">{{ t("auth.panelTitle") }}</p>
                    <p class="panel-body">{{ t("auth.panelBody") }}</p>
                </div>
            </Horizon>
        </aside>
    </div>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
import { requestVoid } from "@/shared/utils";
import Horizon from "@/shared/components/Horizon.vue";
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
    } catch {
        error.value = "auth.errorInvalid";
    } finally {
        busy.value = false;
    }
}

async function requestForgot(email: string): Promise<void> {
    await requestVoid("/auth/forgot-password", { method: "POST", body: JSON.stringify({ email }) });
}
</script>

<style lang="scss" scoped>
.login-page {
    height: 100vh;
    height: 100dvh;
    display: flex;
    background: var(--bg);
}

.pane.left {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    padding: 1.4rem 2rem;
}

.center {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
}

.tagline {
    color: var(--muted);
    margin: 0 0 1.8rem;
    text-align: center;
}

.card {
    width: 22rem;
    max-width: 100%;
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
    padding: 1.6rem;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
}

.field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.85rem;
    color: var(--muted);

    input {
        background: var(--bg);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.65rem 0.8rem;
        font: inherit;
        border-radius: 0.5rem;
        transition: border-color 0.15s ease-out;

        &:focus-visible {
            border-color: var(--accent);
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }
}

.primary {
    background: var(--text);
    color: var(--bg);
    border: none;
    padding: 0.6rem;
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    border-radius: 0.5rem;
    transition: filter 0.15s ease-out;

    &:hover:not(:disabled) {
        filter: brightness(0.94);
    }

    &:active:not(:disabled) {
        filter: brightness(0.88);
    }

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.link {
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.85rem;
    cursor: pointer;
    text-decoration: underline;
    padding: 0;
}

.legal {
    color: var(--muted);
    font-size: 0.75rem;
    margin: 1rem 0 0;
}

.error {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0;
}

.note {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0;
}

/* Horizon panel, inset with rounded corners like the claude.ai login.
   The glow rises from the bottom edge; the copy sits in the dark sky above it. */
.pane.right {
    width: 46%;
    margin: 1.4rem 1.4rem 1.4rem 0;
}

.panel-glow {
    height: 100%;
    border-radius: 1rem;
    border: 1px solid var(--border);
}

.panel-copy {
    padding: 2.5rem;
    max-width: 32rem;
}

.panel-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.5rem;
    margin: 0 0 0.6rem;
}

.panel-body {
    color: var(--muted);
    font-size: 0.9rem;
    margin: 0;
    // Own measure, so "walled garden." never wraps onto a one-word last line.
    max-width: 26rem;
}

@media all and (max-width: variables.$xl) {
    .pane.right {
        display: none;
    }
}

@media all and (max-width: variables.$s) {
    .pane.left {
        padding: 1.4rem 1.2rem;
    }

    .headline {
        font-size: 2.2rem;
    }
}
</style>
