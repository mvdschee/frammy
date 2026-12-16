// Providers the admin can enable and every UI surface lists. Shared because
// admin (configuration, pricing) and usage (panel) both need the labels;
// features never import each other.
export const PROVIDER_OPTIONS: { id: string; label: string }[] = [
    { id: "commandcode", label: "Command Code" },
    { id: "local", label: "Local (Ollama / LM Studio)" },
    { id: "openrouter", label: "OpenRouter" },
    { id: "runware", label: "Runware" },
];

export function providerLabel(id: string): string {
    return PROVIDER_OPTIONS.find((p) => p.id === id)?.label ?? id;
}
