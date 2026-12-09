import { computed, ref } from "vue";
import type { Conversation, Message, MessageAttachment, StreamEvent, ToolCall } from "@/features/chat/api/chat";
import {
    createConversation,
    deleteConversation,
    getMessages,
    listConversations,
    sendMessageStream,
    updateConversation,
    uploadAttachment,
} from "@/features/chat/api/chat";

// Client-side limits, mirroring the server's (core/handlers/attachments.rs).
export const MAX_ATTACHMENTS = 4;
export const MAX_ATTACHMENT_BYTES = 5 * 1024 * 1024;

// A file attached to the draft but not yet sent. `url` is a local object URL
// for the thumbnail; the upload happens at send time (the hero composer has
// no conversation to upload into before the first message).
export interface PendingAttachment {
    file: File;
    url: string;
}

// One round of the live reply. It becomes exactly one persisted assistant
// message, so it carries the same parts in the same order: reasoning, tool
// calls, text.
export interface StreamRound {
    reasoning: string;
    text: string;
    // Calls as assembled by the round's `done` event.
    toolCalls: ToolCall[];
    // A tool call is streaming in or running. Stays set after `done` until
    // the next round opens, which is the first sign the tool finished.
    toolRunning: boolean;
    runningToolName: string | null;
    // The round's `done` event arrived.
    done: boolean;
}

// Live state of the streaming reply while it builds. Cleared once the
// terminal `done`/`error` event arrived, the typewriter caught up and
// persisted history replaced the live bubbles.
export interface StreamState {
    active: boolean;
    rounds: StreamRound[];
}

function newRound(): StreamRound {
    return { reasoning: "", text: "", toolCalls: [], toolRunning: false, runningToolName: null, done: false };
}

function idleStream(): StreamState {
    return { active: false, rounds: [] };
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
// generic banner so the user can act on it (e.g. an unsupported effort).
const errorDetail = ref<string | null>(null);
// Files chosen (or dropped) but not yet sent; they upload with the next send.
const pendingAttachments = ref<PendingAttachment[]>([]);
const attachmentError = ref<string | null>(null);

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
    pending.text = "";
    pending.reasoning = "";
    const done = onDrained;
    onDrained = null;
    done?.();
}

// Resolves once everything queued has been typed out.
function drained(): Promise<void> {
    return new Promise((resolve) => {
        if (drainFrame === null) resolve();
        else onDrained = resolve;
    });
}

const activeConversation = computed(() => conversations.value.find((c) => c.id === activeId.value) ?? null);

function newChat(): void {
    activeId.value = null;
}

export function useChat() {
    // Adds files to the pending strip, with the same guards the server enforces:
    // images only, ≤ 5 MB each, ≤ 4 per message. Rejected files surface a
    // single error message; accepted ones keep a local object URL for the
    // thumbnail.
    function attach(files: File[]): void {
        attachmentError.value = null;
        for (const file of files) {
            if (!file.type.startsWith("image/")) {
                attachmentError.value = "chat.attachNotImage";
                continue;
            }
            if (file.size > MAX_ATTACHMENT_BYTES) {
                attachmentError.value = "chat.attachTooLarge";
                continue;
            }
            if (pendingAttachments.value.length >= MAX_ATTACHMENTS) {
                attachmentError.value = "chat.attachLimit";
                break;
            }
            pendingAttachments.value.push({ file, url: URL.createObjectURL(file) });
        }
    }

    function removePending(index: number): void {
        const [removed] = pendingAttachments.value.splice(index, 1);
        if (removed) URL.revokeObjectURL(removed.url);
        attachmentError.value = null;
    }

    function clearPending(): void {
        for (const pending of pendingAttachments.value) URL.revokeObjectURL(pending.url);
        pendingAttachments.value = [];
        attachmentError.value = null;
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
        flushPending();
        stream.value = idleStream();
        try {
            messages.value = await getMessages(id);
        } catch {
            error.value = "chat.loadMessagesFailed";
        }
    }

    async function create(provider: string, model: string, effort: string): Promise<void> {
        error.value = null;
        errorDetail.value = null;
        try {
            const conversation = await createConversation({ provider, model, effort: effort || null });
            conversations.value = [conversation, ...conversations.value];
            activeId.value = conversation.id;
            messages.value = [];
        } catch {
            error.value = "chat.createFailed";
        }
    }

    async function remove(id: string): Promise<void> {
        await deleteConversation(id);
        conversations.value = conversations.value.filter((c) => c.id !== id);
        if (activeId.value === id) {
            activeId.value = null;
            messages.value = [];
        }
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

    function handleEvent(event: StreamEvent): void {
        // Text or a tool call after a round's `done` opens the next round (a
        // late `title` event does not). Whatever was still queued belongs to
        // the round that produced it, so it is typed out there first.
        const startsRound = event.type === "delta" || event.type === "reasoning" || event.type === "tool_delta";
        if (startsRound && lastRound().done) {
            flushPending();
            stream.value.rounds.push(newRound());
        }
        switch (event.type) {
            case "delta":
                queue("text", event.text);
                break;
            case "reasoning":
                queue("reasoning", event.text);
                break;
            case "tool_delta":
                lastRound().toolRunning = true;
                if (event.tool_call.name) lastRound().runningToolName = event.tool_call.name;
                break;
            case "done": {
                // The round finished: its calls move from "running" to the
                // settled list. With calls, the tool runs next and a new
                // round follows; without, this is the end of the reply.
                const round = lastRound();
                round.toolCalls = event.tool_calls;
                round.done = true;
                break;
            }
            case "error":
                // Show what arrived before the banner; nothing more will come.
                flushPending();
                error.value = "chat.streamFailed";
                errorDetail.value = event.message;
                break;
            case "title":
                // Sidebar updates live when the server generates a title
                // for an untitled conversation.
                conversations.value = conversations.value.map((c) =>
                    c.id === activeId.value ? { ...c, title: event.title } : c,
                );
                break;
        }
    }

    async function send(content: string): Promise<void> {
        const conversationId = activeId.value;
        if (!conversationId || stream.value.active) return;

        error.value = null;
        errorDetail.value = null;
        stream.value = { active: true, rounds: [newRound()] };
        // The bubble shown while the uploads and stream run; its attachments
        // are filled in below so the images never disappear from the chat.
        const optimistic: Message = {
            id: `local-${Date.now()}`,
            conversation_id: conversationId,
            role: "user",
            content,
            reasoning: "",
            tool_call_id: null,
            tool_calls_json: null,
            created_at: new Date().toISOString(),
            attachments: [],
        };
        messages.value = [...messages.value, optimistic];

        // Upload the pending images first; on failure they stay pending so
        // the user can retry.
        let attachmentIds: string[] = [];
        if (pendingAttachments.value.length > 0) {
            try {
                const uploaded = await Promise.all(
                    pendingAttachments.value.map((pendingFile) => uploadAttachment(conversationId, pendingFile.file)),
                );
                attachmentIds = uploaded.map((u) => u.id);
                // The ids are stored already, so the optimistic bubble renders
                // the images through the normal (cached) attachment path while
                // the reply streams — and the refetch reuses the same cache.
                const now = new Date().toISOString();
                optimistic.attachments = uploaded.map((u): MessageAttachment => ({
                    id: u.id,
                    size: u.size,
                    created_at: now,
                }));
            } catch {
                error.value = "chat.attachFailed";
                stream.value = idleStream();
                return;
            }
        }
        clearPending();

        try {
            await sendMessageStream(conversationId, content, attachmentIds, (event) => {
                handleEvent(event);
            });
        } catch {
            error.value = "chat.streamFailed";
        } finally {
            // Let the typewriter finish before swapping in the persisted
            // history, which renders through these same bubbles.
            await drained();
            // The server persists the assistant reply (and tool messages) as
            // it goes, so the round-trip through GET is the source of truth.
            try {
                messages.value = await getMessages(conversationId);
            } catch {
                error.value = "chat.loadMessagesFailed";
            }
            stream.value = idleStream();
            // The server may have generated a title from the first message;
            // the round-trip through the list picks it up.
            try {
                conversations.value = await listConversations();
            } catch {
                error.value = "chat.loadConversationsFailed";
            }
        }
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
        loadConversations,
        select,
        create,
        remove,
        rename,
        updateModel,
        attach,
        removePending,
        send,
        newChat,
    };
}
