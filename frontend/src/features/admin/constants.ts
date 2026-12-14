// Providers the admin can enable in the welcome form. Allowed provider =
// provider with a stored key, or `local` (keyless, configured via the
// LOCAL_MODELS_URL env var). See README.md.
export const PROVIDER_OPTIONS: { id: string; label: string }[] = [
    { id: "commandcode", label: "Command Code" },
    { id: "local", label: "Local (Ollama / LM Studio)" },
    { id: "openrouter", label: "OpenRouter" },
    { id: "runware", label: "Runware" },
];
