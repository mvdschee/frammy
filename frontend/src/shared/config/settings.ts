import { useStorage } from "@vueuse/core";

// App-wide settings, shared across features (not scoped to one slice).
// Persisted in localStorage; the model settings are the defaults applied to
// every new conversation.
export interface ModelSettings {
    provider: string;
    model: string;
    effort: string;
}

const provider = useStorage("frammy.provider", "commandcode");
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

// Server-stored part of SettingsDto, declared locally so shared
// config stays independent of the admin feature.
interface ServerModelDefaults {
    default_model: { provider: string; model: string; effort: string } | null;
    model_defaults: Record<string, string>;
}

// Applies the server-stored defaults to the local settings. Devices stay
// stateless: the server copy is authoritative, localStorage is the cache.
export function applyServerSettings(server: ServerModelDefaults): void {
    const { effort, setDefaults, setModelSettings } = useSettings();

    setDefaults(server.model_defaults ?? {});

    if (server.default_model?.provider && server.default_model?.model) {
        setModelSettings({
            provider: server.default_model.provider,
            model: server.default_model.model,
            effort: server.default_model.effort || effort.value,
        });
    }
}
