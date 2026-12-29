import { ref } from "vue";

// One shared workspace file preview at a time, opened from an HTML/SVG file
// card and rendered in the chat page's studio side panel (module-level state,
// so a card deep in the message list can open it without prop drilling).
export interface FilePreviewTarget {
    conversationId: string;
    path: string;
}

const current = ref<FilePreviewTarget | null>(null);

export function useFilePreview() {
    return {
        current,
        open(target: FilePreviewTarget): void {
            current.value = target;
        },
        close(): void {
            current.value = null;
        },
    };
}
