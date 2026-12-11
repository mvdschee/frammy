// SSE connection layer for the chat stream: the authenticated fetch, frame
// parsing with sequence tracking, the stall watchdog, and the attach/stop
// endpoints the reconnect flow drives. The server keeps a reply running in
// its stream hub after any client disconnect, so a reconnect resumes from
// the last seen sequence number instead of losing the reply.

import { ApiError } from "@/shared/utils";
import { useAuth } from "@/features/auth/composables/useAuth";
import type { StreamEvent } from "@/features/chat/api/chat";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

// The server sends a keepalive comment every 15 s, so any frame inside this
// window proves the connection lives; a silent one is dead (stalled proxy,
// expired socket) and the caller reconnects instead of waiting forever.
export const SSE_STALL_MS = 30_000;

/** Thrown when no frame arrived within [`SSE_STALL_MS`]. */
export class WatchdogError extends Error {
    constructor() {
        super("SSE stall watchdog fired");
    }
}

/** Thrown on the server's `reset` event: the subscriber fell too far behind. */
export class StreamResetError extends Error {
    constructor() {
        super("SSE buffer overflow, reset");
    }
}

// The access cookie lives 15 min; the session watch refreshes it on activity,
// but a request right after an idle stretch can still hit 401. One retry
// through a freshly rotated cookie absorbs that instead of failing the call.
export async function fetchAuthed(url: string, init: RequestInit): Promise<Response> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; every call is the app's own same-origin `/api/v1`
    const send = () => fetch(url, { credentials: "same-origin", ...init });
    let res = await send();
    if (res.status === 401 && (await useAuth().recover())) {
        res = await send();
    }
    return res;
}

/**
 * Opens the send stream: POST the message, response is the reply's SSE.
 * The response carries the run's events from sequence 0 on.
 */
export async function openStream(conversationId: string, content: string, attachmentIds: string[]): Promise<Response> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API messages: invalid conversation id");
    }
    return fetchAuthed(`/api/v1/conversations/${conversationId}/messages`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
            content,
            attachments: attachmentIds.map((id) => ({ id })),
        }),
    });
}

/**
 * Attaches to the conversation's live run. With `after` the server replays
 * everything past that sequence number, then follows live; with `null` it
 * replays the whole run (used when the client has no state, e.g. after a
 * refresh). 404 means no run exists for this conversation.
 */
export async function connectStream(conversationId: string, after: number | null): Promise<Response> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API stream: invalid conversation id");
    }
    const query = after === null ? "" : `?after=${after}`;
    return fetchAuthed(`/api/v1/conversations/${conversationId}/stream${query}`, { method: "GET" });
}

/** Asks the server to stop generating for this conversation's current run. */
export async function stopStream(conversationId: string): Promise<void> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API stream: invalid conversation id");
    }
    const res = await fetchAuthed(`/api/v1/conversations/${conversationId}/stream/stop`, { method: "POST" });
    if (!res.ok && res.status !== 404) {
        throw new ApiError(`conversations/${conversationId}/stream/stop`, res.status);
    }
}

/**
 * Reads an SSE body to completion, emitting parsed events with their
 * sequence number (the SSE `id:` line). Keepalive comment frames count as
 * liveness but carry no event. Throws [`WatchdogError`] on a silent
 * connection and rejects with the abort signal's error on abort.
 */
export function readSse(
    body: ReadableStream<Uint8Array>,
    onEvent: (event: StreamEvent, seq: number | null) => void,
    stallMs: number,
    signal: AbortSignal,
): Promise<void> {
    return new Promise<void>((resolve, reject) => {
        const reader = body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        let timer: ReturnType<typeof setTimeout> | null = null;
        let settled = false;

        const cleanup = (): void => {
            if (timer !== null) clearTimeout(timer);
            signal.removeEventListener("abort", onAbort);
        };
        const settle = (fail: boolean, value: unknown): void => {
            if (settled) return;
            settled = true;
            cleanup();
            // Cancelling the reader closes the underlying connection; the
            // server's hub keeps the run alive regardless.
            void reader.cancel().catch(() => undefined);
            if (fail) reject(value);
            else resolve(value as void);
        };
        function onAbort(): void {
            settle(true, new DOMException("Aborted", "AbortError"));
        }

        const armStall = (): void => {
            if (timer !== null) clearTimeout(timer);
            timer = setTimeout(() => settle(true, new WatchdogError()), stallMs);
        };

        signal.addEventListener("abort", onAbort);
        if (signal.aborted) {
            onAbort();
            return;
        }
        armStall();

        function handleFrame(frame: string): void {
            let seq: number | null = null;
            let data: string | null = null;
            for (const line of frame.split("\n")) {
                if (line.startsWith(":")) continue;
                if (line.startsWith("id:")) {
                    const parsed = Number(line.slice(3).trim());
                    if (Number.isFinite(parsed)) seq = parsed;
                } else if (line.startsWith("data:")) {
                    data = line.slice(5).trim();
                }
            }
            if (data === null) return;
            const event = JSON.parse(data) as StreamEvent;
            if (event.type === "reset") {
                settle(true, new StreamResetError());
                return;
            }
            onEvent(event, seq);
        }

        void (async () => {
            try {
                for (;;) {
                    const { done, value } = await reader.read();
                    armStall();
                    if (done) break;
                    buffer += decoder.decode(value, { stream: true });

                    // SSE frames are separated by a blank line; one `data:`
                    // line per event.
                    let sep = buffer.indexOf("\n\n");
                    while (sep !== -1) {
                        handleFrame(buffer.slice(0, sep));
                        buffer = buffer.slice(sep + 2);
                        sep = buffer.indexOf("\n\n");
                    }
                }
                settle(false, undefined);
            } catch (e) {
                settle(true, e);
            }
        })();
    });
}
