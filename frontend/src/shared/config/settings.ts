import { useStorage } from "@vueuse/core";

// App-wide settings, shared across features (not scoped to one slice).
// Persisted in localStorage; the model settings are the defaults applied to
// every new conversation.
export interface ModelSettings {
    provider: string;
    model: string;
    effort: string;
}

const provider = useStorage("frammy.provider", "openrouter");
const model = useStorage("frammy.model", "");
// Reasoning effort sent with every message; "" = the provider's default.
const effort = useStorage("frammy.effort", "");
// The remembered default model per provider: what a new conversation starts
// on when that provider is picked. The admin form seeds it, picking a model
// in the picker updates it.
const defaults = useStorage<Record<string, string>>("frammy.modelDefaults", {});

export function useSettings() {
    function setModelSettings(next: ModelSettings): void {
        provider.value = next.provider;
        model.value = next.model;
        effort.value = next.effort;
    }

    function setDefault(providerId: string, modelId: string): void {
        if (!providerId || !modelId) return;
        defaults.value = { ...defaults.value, [providerId]: modelId };
    }

    function setDefaults(next: Record<string, string>): void {
        defaults.value = { ...next };
    }

    return { provider, model, effort, defaults, setModelSettings, setDefault, setDefaults };
}
