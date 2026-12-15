// Providers the admin can enable in the welcome form. Allowed provider =
// provider with a stored key, or `local` (configured via the LOCAL_MODELS_URL
// env var; a stored key is only sent when the server requires a token).
// See README.md.
export const PROVIDER_OPTIONS: { id: string; label: string }[] = [
    { id: "commandcode", label: "Command Code" },
    { id: "local", label: "Local (Ollama / LM Studio)" },
    { id: "openrouter", label: "OpenRouter" },
    { id: "runware", label: "Runware" },
];
