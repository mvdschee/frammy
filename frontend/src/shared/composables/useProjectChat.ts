import { useChat } from "@/features/chat/composables/useChat";
import { useSettings } from "@/features/settings/api/userSettings";

// Cross-feature glue for the projects pages: starting a chat inside a project
// needs the chat feature (create / send) and the account's model settings.
// Lives in shared/ so the projects feature does not import chat composables.
export function useProjectChat() {
    const { conversations, stream, pendingArtifact, pendingGroup, pendingProject, create, send, loadConversations } =
        useChat();
    const { provider, model, effort } = useSettings();

    // Creates a chat filed in the project and sends the first message into
    // it. Returns the new conversation id on success so the page can route to
    // the chat; null when the create call failed.
    async function startProjectChat(projectId: string, content: string): Promise<string | null> {
        const conversation = await create(
            provider.value,
            model.value,
            effort.value,
            pendingArtifact.value?.id,
            undefined,
            projectId,
        );
        if (!conversation) return null;
        void send(content);
        return conversation.id;
    }

    // A chat started from the project page is filed by the explicit project
    // id above; a container picked on the hero composer beforehand must not
    // leak into the new chat.
    function clearPendingContainer(): void {
        pendingGroup.value = null;
        pendingProject.value = null;
    }

    return {
        conversations,
        stream,
        pendingArtifact,
        provider,
        model,
        effort,
        startProjectChat,
        clearPendingContainer,
        loadConversations,
    };
}
