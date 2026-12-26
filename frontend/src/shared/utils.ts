// Cross-feature helpers. Per the UI guide: if two features need it, it lives
// here.

import { t, type AcceptedLanguages } from "@/i18n";
import { toastError } from "@/shared/composables/useToast";

/** Largest single file upload accepted by the server (core/handlers/filesystem.rs). */
export const MAX_UPLOAD_BYTES = 25 * 1024 * 1024;

/** A failed API call that carries the HTTP status, so callers can act on it (401, 429, …), plus the
 * machine-readable error `code` for the few failures the client branches on (e.g. `context_hard_cap`). */
export class ApiError extends Error {
    readonly status: number;
    readonly code: string | null;

    constructor(path: string, status: number, code: string | null = null) {
        super(`API ${path}: ${status}`);
        this.status = status;
        this.code = code;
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
        throw apiError(path, res.status, await errorBody(res));
    }
    return (await res.json()) as T;
}

// Status → i18n key for failed calls, shared by every error site: the
// backend redacts and maps errors to statuses, so the client shows one
// generic key per status; the body is read only for the coded `code` field
// (e.g. `context_hard_cap`), never to show text. The fallback is the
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
        throw apiError(path, res.status, await errorBody(res));
    }
}

// The error envelope's `code` field, when there is one and it parses.
async function errorBody(res: Response): Promise<unknown> {
    try {
        return await res.json();
    } catch {
        return null;
    }
}

// Single failure path for both wrappers: a rate-limited call is surfaced to
// the user once, globally, so no call site can forget it; everything else
// stays silent and is handled (or not) by the caller.
function apiError(path: string, status: number, body: unknown): ApiError {
    const code =
        typeof body === "object" &&
        body !== null &&
        "code" in body &&
        typeof (body as { code: unknown }).code === "string"
            ? (body as { code: string }).code
            : null;
    const err = new ApiError(path, status, code);
    if (status === 429) toastError("settings.tooManyRequests");
    return err;
}

function datePart(parts: Intl.DateTimeFormatPart[], type: Intl.DateTimeFormatPartTypes): string {
    return parts.find((part) => part.type === type)?.value ?? "";
}

/** "20 Dec at 19:00" — day-first, 24-hour clock, local time. */
export function formatDateTime(iso: string, language: AcceptedLanguages): string {
    const parts = new Intl.DateTimeFormat(language, {
        day: "numeric",
        month: "short",
        hour: "2-digit",
        minute: "2-digit",
        hourCycle: "h23",
    }).formatToParts(new Date(iso));
    const hour = datePart(parts, "hour");
    const minute = datePart(parts, "minute");
    return `${datePart(parts, "day")} ${datePart(parts, "month")} ${t("settings.timeAt")} ${hour}:${minute}`;
}

/** "20 Dec" — day-first, local time. */
export function formatDate(iso: string, language: AcceptedLanguages): string {
    const parts = new Intl.DateTimeFormat(language, {
        day: "numeric",
        month: "short",
    }).formatToParts(new Date(iso));
    return `${datePart(parts, "day")} ${datePart(parts, "month")}`;
}

/** A token count the way tooltips show it: 9167 → "9.2K", 157000 → "157K". */
export function formatTokenCount(value: number): string {
    const short = (n: number): string => (n < 10 ? n.toFixed(1) : String(Math.round(n))).replace(/\.0$/, "");
    if (value < 1000) return String(value);
    if (value < 1_000_000) return `${short(value / 1000)}K`;
    return `${short(value / 1_000_000)}M`;
}

/** A file size: 512 B, 12.3 KB, 1.2 MB. */
export function formatBytes(size: number): string {
    if (size < 1024) return `${size} B`;
    if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
    return `${(size / 1024 / 1024).toFixed(1)} MB`;
}
