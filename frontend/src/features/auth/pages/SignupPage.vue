<template>
    <div class="login-page">
        <section class="pane left">
            <h1 class="brand">{{ t("app.title") }}</h1>

            <div class="center">
                <h1 class="headline">{{ t("signup.headline") }}</h1>
                <p class="tagline">{{ t("signup.tagline") }}</p>

                <form class="card" @submit.prevent="submit">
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

                    <p v-if="error" role="alert" class="error">{{ t(error) }}</p>

                    <button class="primary" type="submit" :disabled="busy">{{ t("signup.create") }}</button>
                    <button class="link" type="button" @click="router.push('/login')">
                        {{ t("auth.backToLogin") }}
                    </button>
                </form>

                <p class="note">{{ t("signup.note") }}</p>
            </div>
        </section>

        <aside class="pane right" aria-hidden="true"></aside>
    </div>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { useRouter } from "vue-router";
import { t } from "@/i18n";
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
    } catch {
        error.value = "auth.errorSignup";
    } finally {
        busy.value = false;
    }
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

.headline {
    font-family: var(--display);
    font-weight: 400;
    font-size: 3rem;
    margin: 0 0 0.5rem;
    text-align: center;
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

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 1.2rem 0 0;
    max-width: 22rem;
    text-align: center;
}

.error {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0;
}

.pane.right {
    width: 46%;
    margin: 1.4rem 1.4rem 1.4rem 0;
    border-radius: 1rem;
    background:
        linear-gradient(160deg, rgba(112, 52, 209, 0.25), transparent 55%),
        var(--raised) url("/login.jpg") center / cover no-repeat;
    border: 1px solid var(--border);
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
