// Types and endpoints for the per-user provider configuration: enabled
// providers, zero retention, allowed models and the compacting model.
// Backend: src/services/web/handlers/provider_settings.rs.
import { request, requestVoid } from "@/shared/utils";

// --- Wire shapes (mirror the core InstanceSettings model) ---

export interface ProviderSettingsDto {
    provider: string;
    enabled: boolean;
    zero_retention: boolean;
    models: string[];
}

export interface InstanceSettingsDto {
    providers: ProviderSettingsDto[];
    compaction_model: string | null;
}

export interface ModelPricingDto {
    // USD per 1M tokens
    prompt: number;
    completion: number;
    cache_read: number | null;
    cache_write: number | null;
}

export interface ModelInfoDto {
    id: string;
    name: string;
    context_length: number | null;
    pricing: ModelPricingDto | null;
}

export function getSettings(): Promise<InstanceSettingsDto> {
    return request("/providers/settings");
}

export function updateSettings(settings: InstanceSettingsDto): Promise<void> {
    return requestVoid("/providers/settings", {
        method: "PUT",
        body: JSON.stringify(settings),
    });
}

export function listModels(provider: string): Promise<ModelInfoDto[]> {
    return request(`/providers/${provider}/models`);
}
