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

export interface UsageMonthTaskDto {
    // chat | compaction | title | memories | instruction | verification
    task_type: string;
    prompt_tokens: number | null;
    completion_tokens: number | null;
    cached_tokens: number | null;
    cost_usd: number | null;
}

export interface UsageTaskMonthDto {
    month: string; // YYYY-MM
    tasks: UsageMonthTaskDto[];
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
    // The same window grouped by what the calls were for (chat, compaction,
    // title, memories, …): the stacked-bar dimension.
    task_months: UsageTaskMonthDto[];
    providers: UsageProviderDto[];
}

export function getUsage(months: number): Promise<UsageReportDto> {
    return request(`/usage?months=${months}`);
}
