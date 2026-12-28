// Types and endpoints for admin: provider keys (per-user) and the whitelist.
// Backend: src/services/web/handlers/{providers,auth}.rs.
import { request, requestVoid } from "@/shared/utils";

// --- Provider keys (presence only; the key value is never returned) ---

export interface KeyStatus {
    provider: string;
    set: boolean;
}

export function listKeys(): Promise<KeyStatus[]> {
    return request("/providers/keys");
}

export async function setKey(provider: string, key: string): Promise<void> {
    await requestVoid(`/providers/${provider}/key`, {
        method: "PUT",
        body: JSON.stringify({ api_key: key }),
    });
}

export async function deleteKey(provider: string): Promise<void> {
    await requestVoid(`/providers/${provider}/key`, { method: "DELETE" });
}

// --- Whitelist (registration gate; one-time invite) ---

export interface InviteResponse {
    invite_token: string;
}

export function listWhitelist(): Promise<string[]> {
    return request("/admin/whitelist");
}

/** Creates or rotates an email-bound invite; the token is returned once. */
export function invite(email: string): Promise<InviteResponse> {
    return request<InviteResponse>("/admin/whitelist", { method: "POST", body: JSON.stringify({ email }) });
}

export async function removeWhitelisted(email: string): Promise<void> {
    await requestVoid("/admin/whitelist", { method: "DELETE", body: JSON.stringify({ email }) });
}

// --- Background task run log (admin) ---

// One job's last tick, in memory since the server started. Backend:
// src/core/models/tasks.rs TaskTick.
export interface TaskTickDto {
    name: string;
    last_started_at: string | null;
    last_finished_at: string | null;
    last_error: string | null;
}

// One recorded run for one account: error is null on success. Backend:
// src/core/models/tasks.rs TaskRun.
export interface TaskRunDto {
    task: string;
    user_id: string;
    email: string;
    ran_at: string;
    detail: string | null;
    error: string | null;
}

export interface AdminTaskRunsDto {
    ticks: TaskTickDto[];
    runs: TaskRunDto[];
}

export function taskRunsAdmin(): Promise<AdminTaskRunsDto> {
    return request("/admin/tasks/runs");
}

// Wakes one job's loop so its next pass starts now; the run log shows the
// run when it happens.
export async function runTask(name: string): Promise<void> {
    await requestVoid(`/admin/tasks/${name}/run`, { method: "POST" });
}
