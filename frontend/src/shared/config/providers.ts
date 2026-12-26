// Providers the admin can enable and every UI surface lists. Shared because
// admin (configuration, pricing), settings (API keys) and usage both need the
// labels and purposes; features never import each other.

export type ProviderKind = "chat" | "search" | "image";

export interface ProviderOption {
    id: string;
    label: string;
    kind: ProviderKind;
    // i18n key of the one-line purpose shown under the provider name.
    descriptionKey: string;
    // Example format shown in an empty key field.
    placeholder?: string;
    // The key is only sent when the server asks for one (local endpoints).
    keyOptional?: boolean;
}

// Chat providers (models and tool calls). The admin enables these and picks
// their models, so they stay separate from providers that take only a key.
// Command Code leads: it is the default provider everywhere provider choices
// appear.
export const PROVIDER_OPTIONS: ProviderOption[] = [
    {
        id: "commandcode",
        label: "Command Code",
        kind: "chat",
        descriptionKey: "providers.commandcode",
    },
    {
        id: "openrouter",
        label: "OpenRouter",
        kind: "chat",
        descriptionKey: "providers.openrouter",
        placeholder: "sk-or-v1-…",
    },
    {
        id: "local",
        label: "Local endpoint",
        kind: "chat",
        descriptionKey: "providers.local",
        keyOptional: true,
    },
    {
        id: "runware",
        label: "Runware",
        kind: "chat",
        descriptionKey: "providers.runware",
    },
];

// Search providers (web search and page reads). Kept out of PROVIDER_OPTIONS
// on purpose: they take a user key but have no models, so the admin provider
// list must not grow a row for them.
export const SEARCH_PROVIDER_OPTIONS: ProviderOption[] = [
    {
        id: "tavily",
        label: "Tavily",
        kind: "search",
        descriptionKey: "providers.tavily",
        placeholder: "tvly-…",
    },
];

// Every provider a user can store a key for, grouped by what the key powers.
// Image providers join the list under `kind: "image"` and the group appears
// on its own once one is registered.
const KEY_PROVIDER_OPTIONS = [...PROVIDER_OPTIONS, ...SEARCH_PROVIDER_OPTIONS];

const KIND_ORDER: ProviderKind[] = ["chat", "search", "image"];

export const KEY_PROVIDER_GROUPS: { kind: ProviderKind; providers: ProviderOption[] }[] = KIND_ORDER.map((kind) => ({
    kind,
    providers: KEY_PROVIDER_OPTIONS.filter((p) => p.kind === kind),
})).filter((group) => group.providers.length > 0);

export function providerById(id: string): ProviderOption | undefined {
    return KEY_PROVIDER_OPTIONS.find((p) => p.id === id);
}

export function providerLabel(id: string): string {
    return providerById(id)?.label ?? id;
}

export function providerDescription(id: string): string {
    const option = providerById(id);
    return option ? option.descriptionKey : "";
}
