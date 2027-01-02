// Types and endpoints for the chat API (src/services/web/handlers/chat.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

export interface Conversation {
    id: string;
    user_id: string;
    title: string | null;
    provider: string;
    model: string;
    effort: string | null;
    // The artifact this chat works in; null = no artifact.
    artifact_id: string | null;
    // The sidebar group this chat is filed in; null = none. Groups and
    // projects are exclusive.
    group_id: string | null;
    // The project this chat belongs to; null = none. Groups and projects are
    // exclusive; an artifact link may coexist with either.
    project_id: string | null;
    // Isolated mode: nothing from this chat feeds the account memory and
    // other chats cannot search or read it. The sidebar marks it with an
    // asterisk in place of the dot.
    private: boolean;
    created_at: string;
    updated_at: string;
}

// The sidebar filing of a conversation: unfiled, a group, or a project.
// Groups and projects are mutually exclusive; the artifact link is independent.
export type ChatContainer = { kind: "unfiled" } | { kind: "group"; id: string } | { kind: "project"; id: string };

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
    file_name: string | null;
    size: number;
    // MIME string, e.g. "image/jpeg", "text/plain", "application/pdf".
    media_type: string;
    created_at: string;
}

export interface UploadedAttachment extends Omit<MessageAttachment, "created_at"> {}

// One uploaded attachment referenced by a send: the id from upload plus the
// original file name for file attachments.
export interface AttachmentInput {
    id: string;
    file_name: string | null;
}

// The compaction status the chat UI shows the "compact now" button from
// (core/models/compaction.rs CompactionStatus). Compared against the model's
// full context window, the way other tools show context usage.
// `context_window` is null when the model has no saved window: compaction is
// unavailable, not merely unneeded.
export interface CompactionStatus {
    conversation_id: string;
    estimated_tokens: number;
    context_window: number | null;
    suggested: boolean;
    // The send gate: the next send would carry ≥ 90% of the context window,
    // so the composer is locked until the conversation is compacted.
    hard_capped: boolean;
    latest: CompactionRow | null;
}

export interface CompactionRow {
    id: string;
    conversation_id: string;
    summary: string;
    key_moments: { kind: string; text: string; message_ref: string | null }[];
    tokens_before: number;
    tokens_after: number;
    model: string;
    covered_through: string | null;
    created_at: string;
}

// One compaction run as the settings status list shows it (GET /compactions):
// which chat, when, and what the window shrank to. No summary — that stays
// internal.
export interface CompactionRun {
    conversation_id: string;
    conversation_title: string | null;
    tokens_before: number;
    tokens_after: number;
    model: string;
    created_at: string;
}

export interface ToolCall {
    id: string;
    name: string;
    arguments_json: string;
}

// Bounded metadata for a tool call streaming in: index, id when known, name so
// far. The full arguments arrive once in the terminal `done` event.
export interface ToolCallDelta {
    index: number;
    id: string | null;
    name: string;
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

// A tool call as it streams in: the bounded metadata the UI needs (index, id
// once known, name so far). Arguments arrive assembled in the `done` event.
export interface ToolDeltaEvent {
    type: "tool_delta";
    tool_call: ToolCallDelta;
}

export interface DoneEvent {
    type: "done";
    tool_calls: ToolCall[];
    finish_reason: string | null;
}

// A tool call finished executing: the UI settles it and the studio preview
// reloads when the call can change files. Only the id and name travel; the
// arguments already arrived in the `done` event.
export interface ToolDoneEvent {
    type: "tool_done";
    id: string;
    name: string;
}

export interface ErrorEvent {
    type: "error";
    // Stable machine code (e.g. `provider_timeout`); the message is generic.
    code: string;
    message: string;
}

// Generated title for an untitled conversation, pushed after background
// title generation completes.
export interface TitleEvent {
    type: "title";
    title: string;
}

// The subscriber fell too far behind the server's buffer; the connection
// closes and the client falls back to the persisted history.
export interface ResetEvent {
    type: "reset";
}

export type StreamEvent =
    | DeltaEvent
    | ReasoningEvent
    | ToolDeltaEvent
    | DoneEvent
    | ToolDoneEvent
    | ErrorEvent
    | TitleEvent
    | ResetEvent;

// --- REST ---

import { request, requestVoid } from "@/shared/utils";
import { fetchAuthed, uploadFile } from "@/shared/authedFetch";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function listConversations(): Promise<Conversation[]> {
    return request("/conversations");
}

export function createConversation(payload: {
    provider: string;
    model: string;
    effort?: string | null;
    title?: string;
    artifact_id?: string | null;
    container?: ChatContainer;
    // Absent/false = a regular chat.
    private?: boolean;
}): Promise<Conversation> {
    return request("/conversations", { method: "POST", body: JSON.stringify(payload) });
}

export function deleteConversation(id: string): Promise<void> {
    return requestVoid(`/conversations/${id}`, { method: "DELETE" });
}

// Soft-deletes a batch (the sidebar's multi-select); undoable through
// restoreConversations for the server's retention window.
export function deleteConversationsBulk(ids: string[]): Promise<void> {
    return requestVoid("/conversations/bulk-delete", { method: "POST", body: JSON.stringify({ ids }) });
}

// One chat in the trash (the settings "recently deleted" section); the
// deleted_at timestamp is when the undo window started.
export interface TrashedConversation {
    id: string;
    title: string | null;
    updated_at: string;
    deleted_at: string;
}

// The account's trash, for the settings "recently deleted" section.
export function listTrashedConversations(): Promise<TrashedConversation[]> {
    return request("/conversations/trashed");
}

// Undoes one or several soft deletes (the toast's undo action).
export function restoreConversations(ids: string[]): Promise<void> {
    return requestVoid("/conversations/restore", { method: "POST", body: JSON.stringify({ ids }) });
}

// `title` and `effort` are double options: absent = leave unchanged, null =
// clear, a value = set. `container` is a single tagged value: absent = leave
// unchanged, any present value replaces the group/project filing. There is no
// `private` here: it is chosen at creation and cannot be changed afterwards.
export function updateConversation(
    id: string,
    payload: {
        title?: string | null;
        provider?: string;
        model?: string;
        effort?: string | null;
        container?: ChatContainer;
    },
): Promise<Conversation> {
    return request(`/conversations/${id}`, { method: "PATCH", body: JSON.stringify(payload) });
}

export function getCompactionStatus(id: string): Promise<CompactionStatus> {
    return request(`/conversations/${id}/compaction`);
}

// Runs one compaction on demand; skips the background eligibility gates.
export function compactConversation(id: string): Promise<CompactionRow> {
    return request(`/conversations/${id}/compact`, { method: "POST" });
}

// The account's most recent compaction runs, newest first (settings status).
export function recentCompactions(): Promise<CompactionRun[]> {
    return request("/compactions");
}

export async function getMessages(conversationId: string): Promise<Message[]> {
    const all = await request<Message[]>(`/conversations/${conversationId}/messages`);
    // Tool results are represented by the assistant's tool-call row (and file
    // cards); they never render as their own bubbles.
    return all.filter((m) => m.role !== "tool");
}

// Uploads one file (image or document) for the next message.
export async function uploadAttachment(conversationId: string, file: File): Promise<UploadedAttachment> {
    // The id is interpolated into the fetch URL, so only a backend-issued UUIDv4
    // may pass — that format check is the allowlist for the outbound path.
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API attachments: invalid conversation id");
    }
    const uploaded = await uploadFile<UploadedAttachment[]>(`/conversations/${conversationId}/attachments`, file);
    return uploaded[0];
}

// --- Workspace preview tokens (HTML/SVG file cards) ---

interface PreviewTokenResponse {
    token: string;
}

/**
 * Mints the short-lived workspace preview token for the file-card preview URL
 * path. The opaque sandbox iframe cannot rely on cookies for its cross-site
 * asset requests (Firefox omits them), so the token goes into the first path
 * segment instead.
 */
export async function mintWorkspacePreviewToken(conversationId: string): Promise<string> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API preview-token: invalid conversation id");
    }
    const res = await fetchAuthed(`/api/v1/conversations/${conversationId}/preview-token`, {
        method: "POST",
    });
    if (!res.ok) throw new Error(`API /conversations/${conversationId}/preview-token: ${res.status}`);
    const body = (await res.json()) as PreviewTokenResponse;
    return body.token;
}

/** Revokes the conversation's live workspace preview token; fire-and-forget safe. */
export async function revokeWorkspacePreviewToken(conversationId: string): Promise<void> {
    if (!UUID_RE.test(conversationId)) {
        throw new Error("API preview-token: invalid conversation id");
    }
    const res = await fetchAuthed(`/api/v1/conversations/${conversationId}/preview-token`, {
        method: "DELETE",
    });
    if (!res.ok) throw new Error(`API /conversations/${conversationId}/preview-token: ${res.status}`);
}
