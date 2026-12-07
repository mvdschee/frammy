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

export async function login(email: string, password: string): Promise<void> {
    await requestVoid("/auth/login", {
        method: "POST",
        body: JSON.stringify({ email, password }),
    });
}

export async function logout(): Promise<void> {
    await requestVoid("/auth/logout", { method: "POST" });
}

/** Rotates both cookies; no body — the refresh_token cookie does the work. */
export async function refresh(): Promise<void> {
    await requestVoid("/auth/refresh", { method: "POST" });
}
