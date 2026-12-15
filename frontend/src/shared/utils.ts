// Cross-feature helpers. Per the UI guide: if two features need it, it lives
// here.

/** A failed API call that carries the HTTP status, so callers can act on it (401, 429, …). */
export class ApiError extends Error {
    readonly status: number;

    constructor(path: string, status: number) {
        super(`API ${path}: ${status}`);
        this.status = status;
    }
}

/** Same-origin JSON request against `/api/v1`; throws on non-OK. */
export async function request<T>(path: string, init?: RequestInit): Promise<T> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; every call is the app's own same-origin `/api/v1`
    const res = await fetch(`/api/v1${path}`, {
        credentials: "same-origin",
        ...init,
        headers: { "Content-Type": "application/json", ...init?.headers },
    });
    if (!res.ok) {
        throw new ApiError(path, res.status);
    }
    return (await res.json()) as T;
}

// Status → i18n key for failed calls, shared by every error site: the
// backend redacts and maps errors to statuses, so the client shows one
// generic key per status and never reads the body. The fallback is the
// caller's own message key for everything but the shared cases.
export function toErrorKey(err: unknown, fallback: string): string {
    return err instanceof ApiError && err.status === 429 ? "settings.tooManyRequests" : fallback;
}

/** Same as [`request`], for endpoints that return no body. */
export async function requestVoid(path: string, init?: RequestInit): Promise<void> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; every call is the app's own same-origin `/api/v1`
    const res = await fetch(`/api/v1${path}`, {
        credentials: "same-origin",
        ...init,
        headers: { "Content-Type": "application/json", ...init?.headers },
    });
    if (!res.ok) {
        throw new ApiError(path, res.status);
    }
}
