import { createRouter, createWebHistory } from "vue-router";
import { useAuth } from "@/features/auth/composables/useAuth";
import { state } from "@/features/auth/api/auth";
import { getSettings } from "@/features/admin/api/settings";
import { applyServerSettings, useSettings } from "@/shared/config/settings";
import { useStorage } from "@vueuse/core";
import LoginPage from "@/features/auth/pages/LoginPage.vue";
import SetupPage from "@/features/auth/pages/SetupPage.vue";
import SignupPage from "@/features/auth/pages/SignupPage.vue";
import WelcomePage from "@/features/admin/pages/WelcomePage.vue";
import AppLayout from "@/shared/layouts/AppLayout.vue";
import ChatPage from "@/features/chat/pages/ChatPage.vue";

// App-level composition: the guard wires auth (who) + admin (keys) into the
// URL structure. Features stay isolated; the wiring lives here.

// "Skip for now" on the welcome form, remembered per device: once dismissed,
// the app opens at chat until the default model is picked there or the
// welcome form is completed.
const welcomeDismissed = useStorage("frammy.welcomeDismissed", false);

export function dismissWelcome(): void {
    welcomeDismissed.value = true;
}

// Server-stored defaults are the source of truth; loaded once per session on
// the device, whatever it has cached.
let loaded = false;

async function loadServerDefaults(): Promise<void> {
    if (loaded) return;
    try {
        applyServerSettings(await getSettings());
        loaded = true;
    } catch {
        // Server unreachable or no settings yet: retry on the next navigation.
    }
}

export const router = createRouter({
    history: createWebHistory(),
    routes: [
        { path: "/login", component: LoginPage },
        { path: "/signup", component: SignupPage },
        { path: "/setup", component: SetupPage },
        { path: "/welcome", component: WelcomePage },
        // Internal pages render inside the layout shell (sidebar + settings).
        { path: "/", component: AppLayout, children: [{ path: "", component: ChatPage }] },
    ],
});

// First-run probe, cached per guest session. After /setup the account
// exists, so the cache is dropped whenever the probe says first run.
let firstRun: boolean | null = null;

async function isFirstRun(): Promise<boolean> {
    firstRun ??= await state()
        .then((s) => s.first_run)
        .catch(() => false);
    return firstRun;
}

router.beforeEach(async (to) => {
    const auth = useAuth();

    // Resolves init on first use; afterwards re-verifies a session gone stale
    // (access cookie expired while nobody was looking), so the state below is
    // always current.
    await auth.ensureSession();

    if (auth.state.value === "guest") {
        welcomeDismissed.value = false;

        // First run: the app has no account yet — /setup creates the admin.
        if (await isFirstRun()) {
            firstRun = null; // probe again next navigation (setup may finish)
            return to.path === "/setup" ? true : { path: "/setup" };
        }
        if (to.path === "/setup") return { path: "/login" };

        // Guests may sign in or — when invited (whitelist) — sign up.
        return to.path === "/login" || to.path === "/signup" ? true : { path: "/login" };
    }

    // Authed.
    if (to.path === "/login" || to.path === "/signup" || to.path === "/setup") {
        return { path: "/" };
    }

    if (to.path === "/welcome" && !auth.isAdmin.value) return { path: "/" };

    // Every session starts on the server's default model, so a fresh device
    // never opens on an empty picker.
    if (to.path === "/") await loadServerDefaults();

    // Admin lands on the welcome form until a default provider/model is
    // chosen (dismissal is remembered per device). A fresh device loads the
    // choice first instead of seeing the welcome form again. Provider keys
    // are personal and set in the Settings modal, so they are not the
    // trigger here.
    if (to.path === "/" && auth.isAdmin.value && !welcomeDismissed) {
        const { model } = useSettings();
        if (!model.value) return { path: "/welcome" };
    }

    return true;
});
