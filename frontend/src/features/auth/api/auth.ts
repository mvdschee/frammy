// Types and endpoints for the auth API (src/services/web/handlers/auth.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials; the client
// never sees tokens.

import { request, requestVoid } from "@/shared/utils";

export interface Me {
    email: string;
    name: string | null;
    role: "admin" | "user";
}

/** First-run probe: true while no account exists (the app is unsetup). */
export async function state(): Promise<{ first_run: boolean }> {
    return request("/auth/state");
}

/** Who is logged in, or null for a guest (401). */
export async function me(): Promise<Me | null> {
    // foxguard: ignore[js/no-ssrf]
    // same-origin probe of the app's own identity endpoint
    const res = await fetch("/api/v1/auth/me", { credentials: "same-origin" });
    if (res.status === 401) return null;
    if (!res.ok) throw new Error(`API /auth/me: ${res.status}`);
    return (await res.json()) as Me;
}

export interface LoginOptions {
    /** First-run only: the setup token printed in the server log. */
    setupToken?: string;
    /** First-run only: stored on the admin account with the same insert. */
    name?: string;
}

export async function login(email: string, password: string, options: LoginOptions = {}): Promise<void> {
    const { setupToken, name } = options;
    await requestVoid("/auth/login", {
        method: "POST",
        body: JSON.stringify({
            email,
            password,
            ...(setupToken ? { setup_token: setupToken } : {}),
            ...(name ? { name } : {}),
        }),
    });
}

/** Create the account for an invited email (the invite is consumed) and log in. */
export async function register(email: string, password: string, inviteToken: string, name?: string): Promise<void> {
    await requestVoid("/auth/register", {
        method: "POST",
        body: JSON.stringify({
            email,
            password,
            invite_token: inviteToken,
            ...(name ? { name } : {}),
        }),
    });
}

/** Update the display name of the current user; responds with the fresh identity. */
export async function updateName(name: string): Promise<Me> {
    return request("/auth/me", {
        method: "PATCH",
        body: JSON.stringify({ name }),
    });
}

export async function logout(): Promise<void> {
    await requestVoid("/auth/logout", { method: "POST" });
}

// The refresh token is one-time use and the cookie is shared by every tab, so
// two rotations must never overlap: the server treats a consumed token shown
// again as replay and revokes the session. Concurrent callers in this tab
// share one call, and a Web Lock serializes tabs. Web Locks needs a secure
// context; plain HTTP falls back to the uncoordinated call.
let refreshing: Promise<void> | null = null;

/** Rotates both cookies; no body — the refresh_token cookie does the work. */
export function refresh(): Promise<void> {
    refreshing ??= rotate().finally(() => (refreshing = null));
    return refreshing;
}

async function rotate(): Promise<void> {
    const call = () => requestVoid("/auth/refresh", { method: "POST" });
    if (typeof navigator.locks === "undefined") {
        await call();
        return;
    }
    await navigator.locks.request("auth-refresh", call);
}
