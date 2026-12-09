// Types and endpoints for the chat API (src/services/web/handlers/chat.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

export interface Conversation {
    id: string;
    user_id: string;
    title: string | null;
    provider: string;
    model: string;
    effort: string | null;
    created_at: string;
    updated_at: string;
}

export interface Message {
    id: string;
    conversation_id: string;
    role: "system" | "user" | "assistant" | "tool";
    content: string;
    // Thinking text streamed before an assistant reply (empty otherwise).
    reasoning: string;
    tool_call_id: string | null;
    tool_calls_json: string | null;
    created_at: string;
    attachments: MessageAttachment[];
}

export interface MessageAttachment {
    id: string;
    size: number;
    created_at: string;
}

export interface UploadedAttachment {
    id: string;
    size: number;
}

export interface ToolCall {
    id: string;
    name: string;
    arguments_json: string;
}

// --- SSE wire events (sse_event in services/web/handlers/chat.rs) ---

export interface DeltaEvent {
    type: "delta";
    text: string;
}

export interface ReasoningEvent {
    type: "reasoning";
    text: string;
}

// A tool call as assembled so far: the name is complete from its first
// fragment, the arguments may still be an incomplete JSON string.
export interface ToolDeltaEvent {
    type: "tool_delta";
    tool_call: ToolCall;
}

export interface DoneEvent {
    type: "done";
    tool_calls: ToolCall[];
    finish_reason: string | null;
}

export interface ErrorEvent {
    type: "error";
    message: string;
}

// Generated title for an untitled conversation, pushed after background
// title generation completes.
export interface TitleEvent {
    type: "title";
    title: string;
}

export type StreamEvent = DeltaEvent | ReasoningEvent | ToolDeltaEvent | DoneEvent | ErrorEvent | TitleEvent;

// --- REST ---

import { request, requestVoid } from "@/shared/utils";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function listConversations(): Promise<Conversation[]> {
    return request("/conversations");
}

export function createConversation(payload: {
    provider: string;
    model: string;
    effort?: string | null;
    title?: string;
}): Promise<Conversation> {
    return request("/conversations", { method: "POST", body: JSON.stringify(payload) });
}

export function deleteConversation(id: string): Promise<void> {
    return requestVoid(`/conversations/${id}`, { method: "DELETE" });
}

// `effort` is a double option: absent = leave unchanged, null = clear to the provider default.
export function updateConversation(
    id: string,
    payload: { title?: string | null; provider?: string; model?: string; effort?: string | null },
): Promise<Conversation> {
    return request(`/conversations/${id}`, { method: "PATCH", body: JSON.stringify(payload) });
}

export function getMessages(conversationId: string): Promise<Message[]> {
    return request(`/conversations/${conversationId}/messages`);
}

// Uploads one image for the next message. Plain fetch (not request()): the
// JSON Content-Type it forces would break the multipart boundary.
export async function uploadAttachment(conversationId: string, file: File): Promise<UploadedAttachment> {
    // The id is interpolated into the fetch URL, so only a backend-issued UUIDv4
    // may pass — that format check is the allowlist for the outbound path.
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API attachments: invalid conversation id");
    }
    const form = new FormData();
    form.append("file", file);
    // foxguard: ignore[js/no-ssrf]
    const res = await fetch(`/api/v1/conversations/${conversationId}/attachments`, {
        method: "POST",
        credentials: "same-origin",
        body: form,
    });
    if (!res.ok) {
        throw new Error(`API attachments: ${res.status}`);
    }
    const uploaded = (await res.json()) as UploadedAttachment[];
    return uploaded[0];
}

// Sends a message and yields the SSE stream as parsed events. Uses POST +
// fetch because EventSource cannot POST.
export async function sendMessageStream(
    conversationId: string,
    content: string,
    attachmentIds: string[],
    onEvent: (event: StreamEvent) => void,
): Promise<void> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API attachments: invalid conversation id");
    }
    // foxguard: ignore[js/no-ssrf]
    // same-origin POST to the app's own message endpoint; the response is SSE
    const res = await fetch(`/api/v1/conversations/${conversationId}/messages`, {
        method: "POST",
        credentials: "same-origin",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
            content,
            attachments: attachmentIds.map((id) => ({ id })),
        }),
    });

    if (!res.ok || !res.body) {
        throw new Error(`API messages: ${res.status}`);
    }

    const reader = res.body.getReader();
    const decoder = new TextDecoder();
    let buffer = "";

    // SSE frames are separated by a blank line; one `data:` line per event.
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });

        let sep = buffer.indexOf("\n\n");
        while (sep !== -1) {
            const frame = buffer.slice(0, sep);
            buffer = buffer.slice(sep + 2);
            sep = buffer.indexOf("\n\n");

            for (const line of frame.split("\n")) {
                if (!line.startsWith("data:")) continue;
                const data = line.slice(5).trim();
                if (data) onEvent(JSON.parse(data) as StreamEvent);
            }
        }
    }
}
