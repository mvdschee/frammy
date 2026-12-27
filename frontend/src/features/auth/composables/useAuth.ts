import { computed, ref } from "vue";
import * as authApi from "@/features/auth/api/auth";
import type { LoginOptions, Me } from "@/features/auth/api/auth";
import { resetChatState } from "@/features/chat/composables/useChat";
import { resetGroupsState } from "@/features/groups/composables/useGroups";
import { resetProjectsState } from "@/features/projects/composables/useProjects";
import { resetSessionState } from "@/features/settings/api/userSettings";

// Module-level refs: one shared auth state for the whole app (the useSettings
// pattern). App.vue is the consumer that gates the UI on it.
const state = ref<"checking" | "guest" | "authed">("checking");
const me = ref<Me | null>(null);

// The access cookie lives 15 min, so a session untouched this long has to be
// re-verified before it is trusted again. Refreshing at the 10 min mark keeps
// the cookie ahead of its expiry instead of racing it.
const STALE_MS = 10 * 60 * 1000;

let lastVerified = 0;
let inflight: Promise<void> | null = null;
let watching = false;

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
            lastVerified = Date.now();
        })();
        return ready;
    }

    async function login(email: string, password: string, options?: LoginOptions): Promise<void> {
        await authApi.login(email, password, options);
        me.value = await authApi.me();
        state.value = "authed";
        lastVerified = Date.now();
    }

    /** Invite-gated signup: creates the account and logs in. */
    async function register(email: string, password: string, inviteToken: string, name?: string): Promise<void> {
        await authApi.register(email, password, inviteToken, name);
        me.value = await authApi.me();
        state.value = "authed";
        lastVerified = Date.now();
    }

    async function updateName(name: string): Promise<void> {
        me.value = await authApi.updateName(name);
        lastVerified = Date.now(); // a PATCH /me success proves the access cookie
    }

    /**
     * Cheap check before anything trusts the session: when the last
     * verification is older than STALE_MS, rotate (refresh) and re-probe, so a
     * token that expired while nobody was looking never reaches a data call.
     */
    function ensureSession(): Promise<void> {
        if (state.value === "checking") return init();
        if (state.value === "guest") return Promise.resolve();
        if (Date.now() - lastVerified < STALE_MS) return Promise.resolve();

        inflight ??= verify()
            .catch(() => undefined) // server unreachable: retry on the next wake
            .finally(() => (inflight = null));
        return inflight;
    }

    async function verify(): Promise<void> {
        const wasAuthed = state.value === "authed";

        // Rotate first so the access cookie is fresh before the probe; a
        // failed rotation is fine while the access cookie is still valid.
        await authApi.refresh().catch(() => undefined);

        // null on 401 (session over); network/server trouble throws and the
        // caller swallows it, leaving lastVerified alone so the next wake
        // retries.
        const who = await authApi.me();

        me.value = who;
        state.value = who ? "authed" : "guest";
        lastVerified = Date.now();

        // The visibility/focus paths bypass the router guard, so a confirmed
        // dead session has to navigate itself out.
        if (!who && wasAuthed) window.location.assign("/login");
    }

    /**
     * Recovery after a 401 on a data call: rotate the access cookie and
     * re-verify. True means the caller may retry the request once; a false
     * return leaves the session confirmed dead (verify navigates to /login).
     */
    async function recover(): Promise<boolean> {
        if (state.value === "guest") return false;
        try {
            await verify();
        } catch {
            return false; // server unreachable: let the caller surface its own error
        }
        return state.value === "authed";
    }

    /**
     * Keepalive for the long-lived-tab problem: re-verify whenever the tab is
     * seen again after being away, and every STALE_MS while it stays open.
     * Background tabs throttle timers, so the interval also fires shortly
     * after a return — the visibility listener just makes that immediate.
     */
    function startSessionWatch(): void {
        if (watching) return;
        watching = true;

        document.addEventListener("visibilitychange", () => {
            if (document.visibilityState === "visible") void ensureSession();
        });
        window.addEventListener("focus", () => void ensureSession());
        setInterval(() => {
            if (document.visibilityState === "visible") void ensureSession();
        }, STALE_MS);
    }

    async function logout(): Promise<void> {
        await authApi.logout().catch(() => undefined);
        me.value = null;
        state.value = "guest";
        // The server session is gone, so this session's copies go with it:
        // the next account must not see — or write — the previous account's
        // state.
        resetSessionState();
        resetChatState();
        resetGroupsState();
        resetProjectsState();
    }

    return { state, me, isAdmin, init, ensureSession, startSessionWatch, recover, login, register, updateName, logout };
}
