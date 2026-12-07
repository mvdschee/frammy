import { computed, ref } from "vue";
import * as authApi from "@/features/auth/api/auth";
import type { Me } from "@/features/auth/api/auth";

// Module-level refs: one shared auth state for the whole app (the useSettings
// pattern). App.vue is the consumer that gates the UI on it.
const state = ref<"checking" | "guest" | "authed">("checking");
const me = ref<Me | null>(null);

export function useAuth() {
    const isAdmin = computed(() => me.value?.role === "admin");

    // Idempotent: the router guard and app start may both call it; the first
    // call's promise is reused.
    let ready: Promise<void> | null = null;

    /** On app start: probe /me, retry once through refresh on an expired token. */
    function init(): Promise<void> {
        ready ??= (async () => {
            let who = await authApi.me().catch(() => null);
            if (!who) {
                await authApi.refresh().catch(() => undefined);
                who = await authApi.me().catch(() => null);
            }

            me.value = who;
            state.value = who ? "authed" : "guest";
        })();
        return ready;
    }

    async function login(email: string, password: string): Promise<void> {
        await authApi.login(email, password);
        me.value = await authApi.me();
        state.value = "authed";
    }

    async function logout(): Promise<void> {
        await authApi.logout().catch(() => undefined);
        me.value = null;
        state.value = "guest";
    }

    return { state, me, isAdmin, init, login, logout };
}
