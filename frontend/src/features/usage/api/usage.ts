// Types and endpoint for the usage panel (src/services/web/handlers/usage.rs).
import { request } from "@/shared/utils";

export interface UsageMonthProviderDto {
    provider: string;
    prompt_tokens: number | null;
    completion_tokens: number | null;
    cached_tokens: number | null;
    cost_usd: number | null;
    // Cost computed locally from the admin pricing table, not provider-reported.
    estimated: boolean;
}

export interface UsageMonthDto {
    month: string; // YYYY-MM
    providers: UsageMonthProviderDto[];
}

export interface UsageProviderDto {
    provider: string;
    months: number;
    prompt_tokens: number | null;
    completion_tokens: number | null;
    cached_tokens: number | null;
    cost_usd: number | null;
    estimated: boolean;
}

export interface UsageReportDto {
    months: UsageMonthDto[];
    providers: UsageProviderDto[];
}

export function getUsage(months: number): Promise<UsageReportDto> {
    return request(`/usage?months=${months}`);
}
