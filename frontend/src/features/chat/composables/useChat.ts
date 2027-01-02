import { computed, ref } from "vue";
import { t } from "@/i18n";
import { ApiError, MAX_UPLOAD_BYTES } from "@/shared/utils";
import type {
    AttachmentInput,
    ChatContainer,
    CompactionStatus,
    Conversation,
    Message,
    MessageAttachment,
    StreamEvent,
    ToolCall,
} from "@/features/chat/api/chat";
import type { ArtifactListItem } from "@/features/artifacts/api/artifacts";
import type { Group } from "@/features/groups/api/groups";
import type { Project } from "@/features/projects/api/projects";
import type { ModelSettings } from "@/features/settings/api/userSettings";
import {
    compactConversation,
    createConversation,
    deleteConversation,
    deleteConversationsBulk,
    getCompactionStatus,
    getMessages,
    listConversations,
    restoreConversations,
    updateConversation,
    uploadAttachment,
} from "@/features/chat/api/chat";
import {
    SSE_STALL_MS,
    StreamResetError,
    connectStream,
    openStream,
    readSse,
    stopStream,
} from "@/features/chat/api/stream";
import { toastError, toastSuccess, toastUndo } from "@/shared/composables/useToast";
import { composeDesignRef, type DesignReference } from "@/features/chat/lib/designRef";

// Client-side limits, mirroring the server's.
export const MAX_ATTACHMENTS = 4;

// A file attached to the draft but not yet sent. `url` is a local object URL
// for image thumbnails (null for other files); the upload happens at send
// time (the hero composer has no conversation to upload into before the
// first message).
export interface PendingAttachment {
    key: number;
    file: File;
    url: string | null;
}

// One round of the live reply. It becomes exactly one persisted assistant
// message, so it carries the same parts in the same order: reasoning, tool
// calls, text.
export interface StreamRound {
    reasoning: string;
    // Reasoning is still being streamed (or typed out) for this round.
    thinking: boolean;
    text: string;
    // Calls as assembled by the round's `done` event.
    toolCalls: ToolCall[];
    // Ids of this round's calls whose tool finished executing (`tool_done`);
    // the studio preview reloads from these while the turn is still running.
    finishedToolCalls: string[];
    // A tool call is streaming in or running. Stays set after `done` until
    // the next round opens, which is the first sign the tool finished.
    toolRunning: boolean;
    runningToolName: string | null;
    // The round's `done` event arrived.
    done: boolean;
}

// Live state of the streaming reply while it builds. Cleared once the
// terminal `done`/`error` event arrived, the typewriter caught up and
// persisted history replaced the live bubbles. `reconnecting` marks a
// dropped connection working its way back onto the server-side run.
export interface StreamState {
    active: boolean;
    reconnecting: boolean;
    rounds: StreamRound[];
}

function newRound(): StreamRound {
    return {
        reasoning: "",
        thinking: false,
        text: "",
        toolCalls: [],
        finishedToolCalls: [],
        toolRunning: false,
        runningToolName: null,
        done: false,
    };
}

function idleStream(): StreamState {
    return { active: false, reconnecting: false, rounds: [] };
}

// Shared app state: the sidebar (layout feature) and the chat page both work
// on the same conversations, so state is module-level and every useChat()
// call returns the same instance.
const conversations = ref<Conversation[]>([]);
const activeId = ref<string | null>(null);
const messages = ref<Message[]>([]);
const stream = ref<StreamState>(idleStream());
const error = ref<string | null>(null);
// Provider's own message from a stream `error` event, shown under the
// generic banner so the user can act on it (e.g. a zero-retention rejection).
const errorDetail = ref<string | null>(null);

// Stable SSE error codes → i18n keys. The wire carries only a generic
// message; translated wording comes from here.
const STREAM_ERROR_KEYS: Record<string, string> = {
    provider_authentication: "chat.streamErrors.authentication",
    provider_rate_limit: "chat.streamErrors.rateLimit",
    provider_zero_retention: "chat.streamErrors.zeroRetention",
    provider_invalid_request: "chat.streamErrors.invalidRequest",
    provider_invalid_response: "chat.streamErrors.invalidResponse",
    provider_transport: "chat.streamErrors.transport",
    provider_timeout: "chat.streamErrors.timeout",
    provider_response_limit: "chat.streamErrors.responseLimit",
    workspace_unavailable: "chat.streamErrors.workspace",
    tool_round_limit: "chat.streamErrors.toolRoundLimit",
    stream_failed: "chat.streamErrors.streamFailed",
};

function streamErrorDetail(code: string, message: string): string {
    const key = STREAM_ERROR_KEYS[code];
    return key ? t(key) : message;
}
// Files chosen (or dropped) but not yet sent; they upload with the next send.
const pendingAttachments = ref<PendingAttachment[]>([]);
const attachmentError = ref<string | null>(null);
// Artifact chosen for the next new chat; cleared once the conversation exists.
const pendingArtifact = ref<ArtifactListItem | null>(null);
// Sidebar group or project chosen for the next new chat; cleared once the
// conversation exists. Group and project are exclusive.
const pendingGroup = ref<Group | null>(null);
const pendingProject = ref<Project | null>(null);
// Model picked on the hero for the next new chat only: applied to the
// conversation the first send creates, then cleared. Never the account
// default — that lives in the settings document.
const pendingModel = ref<ModelSettings | null>(null);
// Private mode picked on the hero for the next new chat only: the hero's
// lock toggle sets it, the first send bakes it into the conversation, then
// it clears. Never changeable afterwards.
const pendingPrivate = ref(false);
// The element picked in the studio's select mode for the next send. One at a
// time; it rides at the top of the message as a `[design-ref]` line and
// clears on send, on switching or creating a chat, and on logout.
const pendingDesignRef = ref<DesignReference | null>(null);
// Compaction status of the active conversation: drives the "compact now"
// button in the topbar. Refreshed on open and after every send; null when
// the conversation is closed, not owned, or the fetch failed.
const compactionStatus = ref<CompactionStatus | null>(null);

// The reply loop runs server-side (stream hub): a run survives refreshes,
// tab switches and disconnects, and any client re-attaches with the last
// seen sequence number. `stopController` aborts the local connection of the
// loop currently in view; `streamConversation` marks whose stream state is
// live, so a switch mid-run cannot clobber the other conversation's view.
const RECONNECT_DELAYS_MS = [1000, 2000, 4000, 4000];
let stopController: AbortController | null = null;
let streamConversation: string | null = null;

function sleep(ms: number): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Drives one SSE response to completion, feeding events into handleEvent.
 * On a dropped or stalled connection (watchdog) it re-attaches to the
 * server-side run from the last seen sequence number, on a backoff ladder —
 * the reply keeps producing there no matter what the client does. A 404 or
 * a `reset` ends the loop quietly: no replayable run exists and the
 * persisted history is the truth.
 */
async function streamLoop(conversationId: string, res: Response, signal: AbortSignal): Promise<void> {
    let lastSeq: number | null = null;
    let attempt = 0;
    for (;;) {
        let failure: unknown = null;
        try {
            if (res.status === 404) return;
            if (!res.ok || !res.body) {
                throw new ApiError(`conversations/${conversationId}/stream`, res.status);
            }
            await readSse(
                res.body,
                (event, seq) => {
                    if (seq !== null) lastSeq = seq;
                    handleEvent(event);
                },
                SSE_STALL_MS,
                signal,
            );
            return;
        } catch (e) {
            if (signal.aborted) return; // stop() or a switch: the caller refetches history
            if (e instanceof StreamResetError) return; // fell behind: server closed the stream
            failure = e;
        }
        if (attempt >= RECONNECT_DELAYS_MS.length) throw failure;
        stream.value.reconnecting = true;
        await sleep(RECONNECT_DELAYS_MS[attempt]);
        stream.value.reconnecting = false;
        attempt++;
        res = await connectStream(conversationId, lastSeq).catch(() => new Response(null, { status: 503 }));
    }
}

/**
 * Attaches to a live run for `conversationId`, if any, and follows it to
 * completion — how a refresh (or another tab's send) picks the in-flight
 * reply back up. Everything stays quiet when no run exists.
 */
async function followActiveStream(conversationId: string): Promise<void> {
    if (stream.value.active) return;
    let res: Response;
    try {
        res = await connectStream(conversationId, null);
    } catch {
        return; // a quiet probe must not invent errors
    }
    if (res.status === 404 || !res.ok || !res.body) return;
    if (activeId.value !== conversationId || stream.value.active) return;
    streamConversation = conversationId;
    stopController = new AbortController();
    stream.value = { active: true, reconnecting: false, rounds: [] };
    try {
        await streamLoop(conversationId, res, stopController.signal);
    } catch {
        if (activeId.value === conversationId) error.value = "chat.streamFailed";
    } finally {
        if (streamConversation === conversationId) {
            await drained();
            if (activeId.value === conversationId) {
                try {
                    messages.value = await getMessages(conversationId);
                } catch {
                    error.value = "chat.loadMessagesFailed";
                }
                // The estimate moved; the button may appear or disappear.
                void refreshCompaction(conversationId);
            }
            streamConversation = null;
            stream.value = idleStream();
        }
    }
}

// --- Typewriter pacing ---
// Providers often return the whole reply in one or two deltas; unpaced, the
// text pops in at once and the view never scrolls with it. Each backlog is
// budgeted a visible duration and typed out linearly over it (the budget
// refreshes if more deltas keep arriving, so it always terminates).
const pending = { text: "", reasoning: "" };
// Frames left in the current budget, per field.
const budgets = { text: 0, reasoning: 0 };
let drainFrame: number | null = null;
let onDrained: (() => void) | null = null;
// A non-reasoning event has arrived for the current round, so no more
// reasoning will stream once the queued text is typed out.
let reasoningClosed = true;

const MIN_FRAMES = 90; // short replies still animate (~1.5s at 60fps)
const MAX_FRAMES = 360; // a long backlog never takes longer than this (~6s)

function budgetFor(length: number): number {
    return Math.min(MAX_FRAMES, Math.max(MIN_FRAMES, Math.round(length / 8)));
}

// The round currently streaming; deltas only ever go to the newest one.
function lastRound(): StreamRound {
    return stream.value.rounds[stream.value.rounds.length - 1];
}

function drainStep(): void {
    drainFrame = null;
    const round = lastRound();
    for (const field of ["reasoning", "text"] as const) {
        const queued = pending[field];
        if (!queued) {
            budgets[field] = 0;
            continue;
        }
        if (budgets[field] <= 0) budgets[field] = budgetFor(queued.length);
        const n = Math.max(1, Math.ceil(queued.length / budgets[field]));
        round[field] += queued.slice(0, n);
        pending[field] = queued.slice(n);
        budgets[field] -= 1;
    }
    if (reasoningClosed && !pending.reasoning && round.thinking) round.thinking = false;
    if (pending.text || pending.reasoning) {
        drainFrame = requestAnimationFrame(drainStep);
    } else {
        const done = onDrained;
        onDrained = null;
        done?.();
    }
}

function queue(field: "text" | "reasoning", addition: string): void {
    // A fresh backlog gets a new budget; additions to a running one are
    // absorbed by the remaining frames (a grown backlog just types faster,
    // and the budget refreshes when the frames run out).
    if (!pending[field]) budgets[field] = 0;
    pending[field] += addition;
    if (drainFrame === null) drainFrame = requestAnimationFrame(drainStep);
}

// Dumps everything queued straight into the current round (error paths,
// navigation, a round ending before its backlog was typed out) and resolves
// any pending drain waiter.
function flushPending(): void {
    if (stream.value.rounds.length === 0) return;
    if (drainFrame !== null) {
        cancelAnimationFrame(drainFrame);
        drainFrame = null;
    }
    const round = lastRound();
    round.text += pending.text;
    round.reasoning += pending.reasoning;
    round.thinking = false;
    reasoningClosed = true;
    pending.text = "";
    pending.reasoning = "";
    const done = onDrained;
    onDrained = null;
    done?.();
}

// The server moved on from reasoning in the current round; the thinking
// state clears as soon as the queued reasoning has finished typing out.
function closeReasoning(): void {
    reasoningClosed = true;
    if (!pending.reasoning && stream.value.rounds.length > 0) lastRound().thinking = false;
}

// Resolves once everything queued has been typed out.
function drained(): Promise<void> {
    return new Promise((resolve) => {
        if (drainFrame === null) resolve();
        else onDrained = resolve;
    });
}

const activeConversation = computed(() => conversations.value.find((c) => c.id === activeId.value) ?? null);

// Revokes the pending attachments' object URLs and clears the strip. Shared,
// so the session reset below reuses it.
function clearPending(): void {
    for (const file of pendingAttachments.value) {
        if (file.url) URL.revokeObjectURL(file.url);
    }
    pendingAttachments.value = [];
    attachmentError.value = null;
    pendingDesignRef.value = null;
}

// The hero composer's picks only apply to the next new chat. Leaving the
// hero (opening an existing chat) drops them; pending attachments survive so
// a dropped file can still start a fresh chat later.
function clearPendingPicks(): void {
    pendingArtifact.value = null;
    pendingGroup.value = null;
    pendingProject.value = null;
    pendingModel.value = null;
    pendingPrivate.value = false;
    pendingDesignRef.value = null;
}

/**
 * Clears every shared chat ref. Called on logout: the next account must open
 * on an empty sidebar, not the previous account's conversations, messages
 * and live stream.
 */
export function resetChatState(): void {
    // The server-side run keeps going; a reopen just follows it again.
    stopController?.abort();
    stopController = null;
    streamConversation = null;
    conversations.value = [];
    activeId.value = null;
    messages.value = [];
    stream.value = idleStream();
    error.value = null;
    errorDetail.value = null;
    compactionStatus.value = null;
    clearPendingPicks();
    clearPending();

    // The typewriter's queue and scheduled frame belong to the discarded
    // stream: a live drainStep would crash on the now-empty round list.
    if (drainFrame !== null) {
        cancelAnimationFrame(drainFrame);
        drainFrame = null;
    }
    const waiter = onDrained;
    onDrained = null;
    pending.text = "";
    pending.reasoning = "";
    budgets.text = 0;
    budgets.reasoning = 0;
    reasoningClosed = true;
    waiter?.();
}

// Feeds one stream event into the live rounds. Module-level: only touches
// shared state. Text or a tool call after a round's `done` (or into an empty
// round list, e.g. a replay right after a refresh) opens a new round; a late
// `title` event does not. Whatever was still queued belongs to the round
// that produced it, so it is typed out there first.
function handleEvent(event: StreamEvent): void {
    const startsRound = event.type === "delta" || event.type === "reasoning" || event.type === "tool_delta";
    const current = lastRound();
    if (startsRound && (!current || current.done)) {
        flushPending();
        stream.value.rounds.push(newRound());
        reasoningClosed = true;
    }
    switch (event.type) {
        case "delta":
            closeReasoning();
            queue("text", event.text);
            break;
        case "reasoning":
            reasoningClosed = false;
            lastRound().thinking = true;
            queue("reasoning", event.text);
            break;
        case "tool_delta":
            closeReasoning();
            lastRound().toolRunning = true;
            if (event.tool_call.name) lastRound().runningToolName = event.tool_call.name;
            break;
        case "done": {
            closeReasoning();
            // The round finished: its calls move from "running" to the
            // settled list. With calls, the tool runs next and a new round
            // follows; without, this is the end of the reply. With no round
            // at all (nothing streamed before the terminal event) there is
            // nothing to settle.
            const round = lastRound();
            if (round && !round.done) {
                round.toolCalls = event.tool_calls;
                round.done = true;
            }
            break;
        }
        case "tool_done": {
            // The call's tool finished executing. Mark it finished so the
            // preview can reload mid-turn and the trace stops pulsing.
            const round = lastRound();
            if (round) {
                if (
                    round.toolCalls.some((call) => call.id === event.id) &&
                    !round.finishedToolCalls.includes(event.id)
                ) {
                    round.finishedToolCalls.push(event.id);
                }
                if (round.toolCalls.length > 0 && round.finishedToolCalls.length >= round.toolCalls.length) {
                    round.toolRunning = false;
                    round.runningToolName = null;
                }
            }
            break;
        }
        case "error":
            // Show what arrived before the banner; nothing more will come.
            flushPending();
            error.value = "chat.streamFailed";
            errorDetail.value = streamErrorDetail(event.code, event.message);
            break;
        case "title":
            // Sidebar updates live when the server generates a title
            // for an untitled conversation.
            conversations.value = conversations.value.map((c) =>
                c.id === activeId.value ? { ...c, title: event.title } : c,
            );
            break;
        case "reset":
            // Handled by streamLoop (falls back to history); nothing to render.
            break;
    }
}

function newChat(): void {
    // The run keeps going server-side; reopening the chat follows it.
    stopController?.abort();
    activeId.value = null;
    compactionStatus.value = null;
}

/** The server's compaction view of one conversation, for the button. */
async function refreshCompaction(id: string): Promise<void> {
    try {
        const status = await getCompactionStatus(id);
        // The fetch can outlive a conversation switch; only the active
        // conversation's status may land.
        if (activeId.value === id) compactionStatus.value = status;
    } catch {
        if (activeId.value === id) compactionStatus.value = null;
    }
}

// Runs one compaction now; the re-fetched status drops below the button
// threshold, so the button disappears (raw messages are never touched).
// The model follows the account's local-only setting on the server.
async function compact(id: string): Promise<void> {
    try {
        await compactConversation(id);
        await refreshCompaction(id);
        toastSuccess("chat.compacted");
    } catch {
        toastError("chat.compactFailed");
    }
}

let pendingSequence = 0;

export function useChat() {
    // Adds files to the pending strip, with the same guards the server enforces:
    // ≤ 25 MB each, ≤ 4 per message. Images get a local object URL for the
    // thumbnail; other files render as file chips.
    function attach(files: File[]): void {
        attachmentError.value = null;
        for (const file of files) {
            if (file.size > MAX_UPLOAD_BYTES) {
                attachmentError.value = "chat.attachTooLarge";
                continue;
            }
            if (pendingAttachments.value.length >= MAX_ATTACHMENTS) {
                attachmentError.value = "chat.attachLimit";
                break;
            }
            const isImage = file.type.startsWith("image/");
            pendingAttachments.value.push({
                key: pendingSequence++,
                file,
                url: isImage ? URL.createObjectURL(file) : null,
            });
        }
    }

    function removePending(index: number): void {
        const [removed] = pendingAttachments.value.splice(index, 1);
        if (removed?.url) URL.revokeObjectURL(removed.url);
        attachmentError.value = null;
    }

    function setDesignRef(reference: DesignReference): void {
        pendingDesignRef.value = reference;
    }

    function clearDesignRef(): void {
        pendingDesignRef.value = null;
    }

    async function loadConversations(): Promise<void> {
        error.value = null;
        errorDetail.value = null;
        try {
            conversations.value = await listConversations();
        } catch {
            error.value = "chat.loadConversationsFailed";
        }
    }

    async function select(id: string): Promise<void> {
        activeId.value = id;
        clearPendingPicks();
        // The previous conversation's stream loop stops quietly; its run
        // keeps going server-side and is followed again on the way back.
        stopController?.abort();
        flushPending();
        stream.value = idleStream();
        compactionStatus.value = null;
        try {
            messages.value = await getMessages(id);
        } catch {
            error.value = "chat.loadMessagesFailed";
        }
        // The button's visibility comes from the server's own estimate.
        void refreshCompaction(id);
        // A run may be live for this conversation (another tab sent, or this
        // tab refreshed mid-reply): attach quietly and follow it.
        void followActiveStream(id);
    }

    // Creates a conversation on the shared model settings and opens it. An
    // optional artifact links the new chat to that artifact; an optional group
    // or project files it (exclusive); `isPrivate` marks it isolated.
    // Returns null on failure so a caller (the sidebar's "New design") can
    // offer a retry.
    async function create(
        provider: string,
        model: string,
        effort: string,
        artifactId?: string,
        groupId?: string,
        projectId?: string,
        isPrivate?: boolean,
    ): Promise<Conversation | null> {
        error.value = null;
        errorDetail.value = null;
        try {
            const container: ChatContainer | undefined = groupId
                ? { kind: "group", id: groupId }
                : projectId
                  ? { kind: "project", id: projectId }
                  : undefined;
            const conversation = await createConversation({
                provider,
                model,
                effort: effort || null,
                artifact_id: artifactId ?? null,
                container,
                private: isPrivate ?? false,
            });
            conversations.value = [conversation, ...conversations.value];
            activeId.value = conversation.id;
            messages.value = [];
            clearPendingPicks();
            return conversation;
        } catch {
            error.value = "chat.createFailed";
            return null;
        }
    }

    // Moves a chat into a group or project, or out of its container, with the
    // single tagged container value.
    async function move(id: string, target: { groupId?: string | null; projectId?: string | null }): Promise<void> {
        const container: ChatContainer = target.groupId
            ? { kind: "group", id: target.groupId }
            : target.projectId
              ? { kind: "project", id: target.projectId }
              : { kind: "unfiled" };
        const updated = await updateConversation(id, { container });
        conversations.value = conversations.value.map((c) => (c.id === id ? updated : c));
    }

    async function remove(id: string): Promise<void> {
        if (activeId.value === id) {
            // Don't leave a server-side run writing into a deleted conversation.
            stopController?.abort();
            await stopStream(id).catch(() => undefined);
        }
        await deleteConversation(id);
        const removed = conversations.value.find((c) => c.id === id);
        conversations.value = conversations.value.filter((c) => c.id !== id);
        if (activeId.value === id) {
            activeId.value = null;
            messages.value = [];
        }
        // The delete is a soft delete server-side; the toast offers the undo
        // for 15 seconds. Undo restores the list entry but not the open view.
        if (removed) {
            toastUndo(t("chat.deleted"), "common.undo", () => {
                void restoreAndReinsert([removed]);
            });
        }
    }

    /** The undo half of a delete: restore on the server, re-insert locally. */
    async function restoreAndReinsert(removed: Conversation[]): Promise<void> {
        try {
            await restoreConversations(removed.map((c) => c.id));
            // The list order is the server's `updated_at DESC`; a deleted
            // conversation kept its timestamp, so this puts it back in place.
            conversations.value = [...conversations.value, ...removed].sort((a, b) =>
                b.updated_at.localeCompare(a.updated_at),
            );
        } catch {
            toastError("chat.restoreFailed");
        }
    }

    /** Soft-deletes the sidebar's multi-select, one undo toast for the batch. */
    async function removeBulk(ids: string[]): Promise<void> {
        const removed = conversations.value.filter((c) => ids.includes(c.id));
        if (activeId.value && ids.includes(activeId.value)) {
            stopController?.abort();
            await stopStream(activeId.value).catch(() => undefined);
            activeId.value = null;
            messages.value = [];
        }
        await deleteConversationsBulk(ids);
        conversations.value = conversations.value.filter((c) => !ids.includes(c.id));
        toastUndo(t("chat.bulkDeleted").replace("{n}", String(removed.length)), "common.undo", () => {
            void restoreAndReinsert(removed);
        });
    }

    async function rename(id: string, title: string): Promise<void> {
        const updated = await updateConversation(id, { title });
        conversations.value = conversations.value.map((c) => (c.id === id ? updated : c));
    }

    // Switches the model or effort of a conversation between messages.
    async function updateModel(id: string, next: { provider: string; model: string; effort: string }): Promise<void> {
        const updated = await updateConversation(id, {
            provider: next.provider,
            model: next.model,
            effort: next.effort || null,
        });
        conversations.value = conversations.value.map((c) => (c.id === id ? updated : c));
    }

    async function send(content: string): Promise<void> {
        const conversationId = activeId.value;
        if (!conversationId || stream.value.active) return;

        error.value = null;
        errorDetail.value = null;
        streamConversation = conversationId;
        stopController = new AbortController();
        stream.value = { active: true, reconnecting: false, rounds: [newRound()] };
        // The picked element rides at the top of the message as a marker line;
        // the optimistic bubble renders it as the same chip, and the ref stays
        // pending until the uploads succeed below.
        const designRef = pendingDesignRef.value;
        const wireContent = designRef ? composeDesignRef(designRef, content) : content;
        // The bubble shown while the uploads and stream run; its attachments
        // are filled in below so files never disappear from the chat.
        const optimistic: Message = {
            id: `local-${Date.now()}`,
            conversation_id: conversationId,
            role: "user",
            content: wireContent,
            reasoning: "",
            tool_call_id: null,
            tool_calls_json: null,
            created_at: new Date().toISOString(),
            attachments: [],
        };
        messages.value = [...messages.value, optimistic];

        // Upload the pending files first; on failure they stay pending so
        // the user can retry.
        let attachmentInputs: AttachmentInput[] = [];
        if (pendingAttachments.value.length > 0) {
            try {
                const uploaded = await Promise.all(
                    pendingAttachments.value.map((pendingFile) => uploadAttachment(conversationId, pendingFile.file)),
                );
                attachmentInputs = uploaded.map((u) => ({ id: u.id, file_name: u.file_name }));
                // The ids are stored already, so the optimistic bubble renders
                // the files through the normal (cached) attachment path while
                // the reply streams — and the refetch reuses the same cache.
                // The bubble must be swapped in immutably: `optimistic` is the
                // raw object behind the reactive array, so assigning to it
                // would not trigger a re-render and the files would only
                // appear after the stream ends.
                const now = new Date().toISOString();
                const attachments: MessageAttachment[] = uploaded.map((u) => ({
                    id: u.id,
                    file_name: u.file_name,
                    size: u.size,
                    media_type: u.media_type,
                    created_at: now,
                }));
                messages.value = messages.value.map((m) => (m.id === optimistic.id ? { ...m, attachments } : m));
            } catch (e) {
                error.value = e instanceof ApiError && e.status === 429 ? "chat.rateLimited" : "chat.attachFailed";
                stream.value = idleStream();
                return;
            }
        }
        clearPending();

        try {
            // The response is the reply's SSE; streamLoop re-attaches to the
            // server-side run if the connection drops or stalls.
            const res = await openStream(conversationId, wireContent, attachmentInputs);
            await streamLoop(conversationId, res, stopController.signal);
        } catch (e) {
            if (activeId.value === conversationId) {
                error.value =
                    e instanceof ApiError && e.code === "context_hard_cap"
                        ? "chat.contextFull"
                        : e instanceof ApiError && e.status === 429
                          ? "chat.rateLimited"
                          : "chat.streamFailed";
            }
        } finally {
            // Let the typewriter finish before swapping in the persisted
            // history, which renders through these same bubbles.
            await drained();
            // The server persists the assistant reply (and tool messages) as
            // it goes, so the round-trip through GET is the source of truth.
            // Only when the user is still looking at this conversation — a
            // switch mid-stream must not clobber the other chat's view (its
            // run is followed there through attach-on-open).
            if (activeId.value === conversationId) {
                try {
                    messages.value = await getMessages(conversationId);
                } catch {
                    error.value = "chat.loadMessagesFailed";
                }
                // The estimate moved; the button may appear or disappear.
                void refreshCompaction(conversationId);
            }
            if (streamConversation === conversationId) {
                streamConversation = null;
                stream.value = idleStream();
            }
            // The server may have generated a title from the first message;
            // the round-trip through the list picks it up.
            try {
                conversations.value = await listConversations();
            } catch {
                error.value = "chat.loadConversationsFailed";
            }
        }
    }

    /** Stops the current run server-side; partial output persists. */
    async function stop(): Promise<void> {
        const conversationId = activeId.value;
        if (!conversationId || !stream.value.active) return;
        stopController?.abort();
        await stopStream(conversationId).catch(() => undefined);
    }

    return {
        conversations,
        activeId,
        activeConversation,
        messages,
        stream,
        error,
        errorDetail,
        pendingAttachments,
        attachmentError,
        pendingArtifact,
        pendingGroup,
        pendingProject,
        pendingModel,
        pendingPrivate,
        pendingDesignRef,
        compactionStatus,
        loadConversations,
        select,
        create,
        move,
        remove,
        removeBulk,
        rename,
        updateModel,
        compact,
        attach,
        removePending,
        setDesignRef,
        clearDesignRef,
        send,
        stop,
        newChat,
    };
}
