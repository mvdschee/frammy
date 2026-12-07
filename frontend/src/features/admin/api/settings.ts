// Types and endpoints for the per-user provider configuration: enabled
// providers, zero retention, allowed models and each provider's compacting
// model. Backend: src/services/web/handlers/provider_settings.rs.
import { request, requestVoid } from "@/shared/utils";

// --- Wire shapes (mirror the core InstanceSettings model) ---

export interface ProviderSettingsDto {
    provider: string;
    enabled: boolean;
    zero_retention: boolean;
    models: string[];
    // Compacts long conversations and generates titles on this provider;
    // null = the conversation's own model is used.
    compaction_model: string | null;
}

export interface InstanceSettingsDto {
    providers: ProviderSettingsDto[];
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

// --- Model verification (admin) ---

// Outcome of the per-model test request. `ok` = reachable with the admin's
// key; `zdr` = no zero-retention endpoints for the model; `error` = anything
// else (detail carries the provider message).
export type VerificationStatus = "ok" | "zdr" | "error";

export interface ModelVerificationDto {
    model: string;
    status: VerificationStatus;
    detail: string | null;
    verified_at: string;
}

export function verifyModels(provider: string, models: string[]): Promise<ModelVerificationDto[]> {
    return request(`/admin/providers/${provider}/verify`, {
        method: "POST",
        body: JSON.stringify({ models }),
    });
}

export function listVerifications(provider: string): Promise<ModelVerificationDto[]> {
    return request(`/admin/providers/${provider}/verify`);
}
