// Providers the admin can enable in the welcome form. Allowed provider =
// provider with a stored key (see README.md).
export const PROVIDER_OPTIONS: { id: string; label: string }[] = [
    { id: "commandcode", label: "Command Code" },
    { id: "openrouter", label: "OpenRouter" },
    { id: "runware", label: "Runware" },
];
