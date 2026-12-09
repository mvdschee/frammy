import { computed, ref } from "vue";
import type { Conversation, Message, StreamEvent, ToolCall } from "@/features/chat/api/chat";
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

// Live state of the streaming reply while it builds. Cleared once the
// terminal `done`/`error` event arrives and persisted history is reloaded.
export interface StreamState {
    active: boolean;
    text: string;
    reasoning: string;
    toolRunning: boolean;
    // Tool calls completed in earlier rounds of this reply.
    toolCalls: ToolCall[];
}

// Shared app state: the sidebar (layout feature) and the chat page both work
// on the same conversations, so state is module-level and every useChat()
// call returns the same instance.
const conversations = ref<Conversation[]>([]);
const activeId = ref<string | null>(null);
const messages = ref<Message[]>([]);
const stream = ref<StreamState>({ active: false, text: "", reasoning: "", toolRunning: false, toolCalls: [] });
const error = ref<string | null>(null);
// Provider's own message from a stream `error` event, shown under the
// generic banner so the user can act on it (e.g. an unsupported effort).
const errorDetail = ref<string | null>(null);
// Files chosen (or dropped) but not yet sent; they upload with the next send.
const pendingAttachments = ref<PendingAttachment[]>([]);
const attachmentError = ref<string | null>(null);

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
        stream.value = { active: false, text: "", reasoning: "", toolRunning: false, toolCalls: [] };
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
        switch (event.type) {
            case "delta":
                stream.value.text += event.text;
                break;
            case "reasoning":
                stream.value.reasoning += event.text;
                break;
            case "tool_delta":
                stream.value.toolRunning = true;
                break;
            case "done":
                // A tool round finished: its calls move from "running" to the
                // settled list; the next round (if any) re-opens the spinner.
                stream.value.toolCalls.push(...event.tool_calls);
                break;
            case "error":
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
        stream.value = { active: true, text: "", reasoning: "", toolRunning: false, toolCalls: [] };
        messages.value = [
            ...messages.value,
            {
                id: `local-${Date.now()}`,
                conversation_id: conversationId,
                role: "user",
                content,
                tool_call_id: null,
                tool_calls_json: null,
                created_at: new Date().toISOString(),
                attachments: [],
            },
        ];

        // Upload the pending images first; on failure they stay pending so
        // the user can retry.
        let attachmentIds: string[] = [];
        if (pendingAttachments.value.length > 0) {
            try {
                attachmentIds = await Promise.all(
                    pendingAttachments.value.map((pending) =>
                        uploadAttachment(conversationId, pending.file).then((u) => u.id),
                    ),
                );
            } catch {
                error.value = "chat.attachFailed";
                stream.value = { active: false, text: "", reasoning: "", toolRunning: false, toolCalls: [] };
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
            // The server persists the assistant reply (and tool messages) as
            // it goes, so the round-trip through GET is the source of truth.
            try {
                messages.value = await getMessages(conversationId);
            } catch {
                error.value = "chat.loadMessagesFailed";
            }
            stream.value = { active: false, text: "", reasoning: "", toolRunning: false, toolCalls: [] };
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
