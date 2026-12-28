// Types and endpoints for the per-user settings document: the provider
// configuration (enabled providers, zero retention, allowed models, each
// provider's compacting model) plus the default model settings.
// Backend: src/services/web/handlers/instance_settings.rs.
import { request, requestVoid } from "@/shared/utils";

// --- Wire shapes (mirror the core Settings model) ---

export interface ProviderSettingsDto {
    provider: string;
    enabled: boolean;
    zero_retention: boolean;
    models: string[];
    // Context window per selected model, in tokens; filled from the live
    // listing or by hand for providers that don't publish one.
    context_windows?: Record<string, number>;
    // Runs this provider's background tasks (compaction, chat titles,
    // instruction gathering); null = the conversation's own model is used.
    task_model: string | null;
    // The model pre-selected in the picker for this provider; also the
    // fallback when the instance has no default model.
    default_model: string | null;
}

export interface DefaultModelDto {
    provider: string;
    model: string;
    // Reasoning effort; null = the provider's default.
    effort: string | null;
}

export interface WebSearchSettingsDto {
    // Registered search provider id (tavily today).
    provider: string;
    enabled: boolean;
}

export interface SettingsDto {
    providers: ProviderSettingsDto[];
    // Default model for new conversations; null = none chosen yet.
    default_model: DefaultModelDto | null;
    // Web search toggle; absent/null = off. Users supply the search
    // provider's key in their own API keys section.
    web_search?: WebSearchSettingsDto | null;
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

// The instance document is instance policy: fetched once per session and
// kept in memory (a reload fetches again), invalidated by every save.
let cached: Promise<SettingsDto> | null = null;

export function getSettings(): Promise<SettingsDto> {
    cached ??= request<SettingsDto>("/settings").catch((e) => {
        cached = null; // a failed fetch must not poison the session
        throw e;
    });
    return cached;
}

export async function updateSettings(settings: SettingsDto): Promise<void> {
    await requestVoid("/settings", {
        method: "PUT",
        body: JSON.stringify(settings),
    });
    cached = null; // the next reader must see the saved document
}

export function listModels(provider: string): Promise<ModelInfoDto[]> {
    return request(`/providers/${provider}/models`);
}

// Explicit admin model refresh: fetches the live listing with the admin's key
// and seeds the provider's selected models' published rates. Read-only model
// polling (e.g. the local availability check) stays on listModels.
export function refreshModels(provider: string): Promise<ModelInfoDto[]> {
    return request(`/admin/providers/${provider}/models/refresh`, { method: "POST" });
}

// --- Model verification (admin) ---

// Outcome of the per-model test request. `ok` = reachable with the admin's
// key; `zdr` = no zero-retention endpoints for the model; `error` = anything
// else (detail carries a generic safe message, never raw provider text).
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

// --- Model pricing (admin) ---

export interface PricingEntryDto {
    provider: string;
    model: string;
    // USD per 1M tokens; null = not set.
    prompt: number | null;
    completion: number | null;
    cache_read: number | null;
    cache_write: number | null;
    // An admin override; model refreshes never clobber manual rows.
    manual: boolean;
    updated_at: string;
}

export interface PricingPayload {
    provider: string;
    model: string;
    prompt: number | null;
    completion: number | null;
    cache_read: number | null;
    cache_write: number | null;
}

export function listPricing(): Promise<PricingEntryDto[]> {
    return request("/admin/pricing");
}

export function savePricing(payload: PricingPayload): Promise<PricingEntryDto> {
    return request("/admin/pricing", { method: "PUT", body: JSON.stringify(payload) });
}

export function deletePricing(provider: string, model: string): Promise<void> {
    const encodedModel = model.split("/").map(encodeURIComponent).join("/");
    return requestVoid(`/admin/pricing/${encodeURIComponent(provider)}/${encodedModel}`, {
        method: "DELETE",
    });
}
