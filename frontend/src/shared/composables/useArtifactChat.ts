import { useChat } from "@/features/chat/composables/useChat";
import { useSettings } from "@/features/settings/api/userSettings";

interface ArtifactRef {
    id: string;
    latest_conversation_id: string | null;
}

// Cross-feature glue for the artifacts library: opening an artifact needs the
// chat feature (select / create) and the account's model settings. Lives in
// shared/ so the artifacts feature does not import the chat feature.
export function useArtifactChat() {
    const { create, select, loadConversations } = useChat();
    const { provider, model, effort } = useSettings();

    // Clicking an artifact: open its latest linked chat, or start one when no
    // live chat points at it.
    async function openArtifact(artifact: ArtifactRef): Promise<string | null> {
        if (artifact.latest_conversation_id) {
            await select(artifact.latest_conversation_id);
            return artifact.latest_conversation_id;
        }
        return startArtifactChat(artifact);
    }

    // Always starts a fresh chat linked to the artifact.
    async function startArtifactChat(artifact: ArtifactRef): Promise<string | null> {
        const conversation = await create(provider.value, model.value, effort.value, artifact.id);
        return conversation?.id ?? null;
    }

    return { openArtifact, startArtifactChat, refreshConversations: loadConversations };
}
