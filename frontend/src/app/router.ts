import { createRouter, createWebHistory } from "vue-router";
import { useAuth } from "@/features/auth/composables/useAuth";
import { state } from "@/features/auth/api/auth";
import { getSettings } from "@/features/admin/api/settings";
import {
    applyInstanceSettings,
    applyUserSettings,
    getUserSettings,
    useSettings,
} from "@/features/settings/api/userSettings";
import LoginPage from "@/features/auth/pages/LoginPage.vue";
import SetupPage from "@/features/auth/pages/SetupPage.vue";
import SignupPage from "@/features/auth/pages/SignupPage.vue";
import WelcomePage from "@/features/admin/pages/WelcomePage.vue";
import AppLayout from "@/shared/layouts/AppLayout.vue";
import ChatPage from "@/features/chat/pages/ChatPage.vue";
import ArtifactsPage from "@/features/artifacts/pages/ArtifactsPage.vue";
import ProjectsPage from "@/features/projects/pages/ProjectsPage.vue";
import ProjectPage from "@/features/projects/pages/ProjectPage.vue";

// App-level composition: the guard wires auth (who) + admin (keys) into the
// URL structure. Features stay isolated; the wiring lives here.

// Server-stored state is the source of truth; loaded into memory only (no
// localStorage): the account's settings document (pick and welcome dismissal)
// plus the instance document the welcome gate reads. Keyed by the account, so
// a switch (logout → another login) re-reads instead of serving the previous
// account's session copy.
let loadedFor: string | null = null;

async function loadServerState(): Promise<void> {
    const account = useAuth().me.value?.email ?? null;
    if (loadedFor === account) return;
    try {
        // One parallel round trip; the instance doc is applied first because
        // it seeds the fallback the account's own pick may override.
        const [instance, user] = await Promise.all([getSettings(), getUserSettings()]);
        applyInstanceSettings(instance);
        applyUserSettings(user);
        loadedFor = account;
    } catch {
        // Server unreachable or nothing stored yet: retry on the next navigation.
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
        // The active conversation lives in the URL: /chat/:id deep-links a
        // chat and a refresh reopens it (and picks up its live stream).
        {
            path: "/",
            component: AppLayout,
            children: [
                { path: "", component: ChatPage },
                { path: "chat/:id", component: ChatPage },
                { path: "artifacts", component: ArtifactsPage },
                { path: "projects", component: ProjectsPage },
                { path: "projects/:id", component: ProjectPage },
            ],
        },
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
        // Logout invalidated the loaded session copy; the next authed
        // navigation re-reads it for whoever signs in.
        loadedFor = null;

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

    // Every session starts on the account's server-stored settings, so a
    // fresh device opens exactly where this account left off. Chats live on
    // their own URL now (/chat/:id), so a refresh or deep link must load the
    // same state the home and welcome routes would; the load self-skips once
    // it holds the current account's copy, so this is one round trip.
    await loadServerState();

    // Admin lands on the welcome form until the instance default model is
    // chosen, or until they dismissed it on this account (remembered across
    // devices). Their own pick is account state, not instance policy, so it
    // is not the trigger here; provider keys are personal and live in the
    // Settings modal either way.
    if (to.path === "/" && auth.isAdmin.value && loadedFor !== null) {
        const { hasInstanceDefault, welcomeDismissed } = useSettings();
        if (!hasInstanceDefault.value && !welcomeDismissed.value) return { path: "/welcome" };
    }

    return true;
});
