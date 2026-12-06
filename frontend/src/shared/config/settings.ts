import { useStorage } from "@vueuse/core";

// App-wide settings, shared across features (not scoped to one slice).
// Persisted in localStorage; the model settings are the defaults applied to
// every new conversation.
export interface ModelSettings {
    provider: string;
    model: string;
}

const provider = useStorage("frammy.provider", "openrouter");
const model = useStorage("frammy.model", "");

export function useSettings() {
    function setModelSettings(next: ModelSettings): void {
        provider.value = next.provider;
        model.value = next.model;
    }

    return { provider, model, setModelSettings };
}
