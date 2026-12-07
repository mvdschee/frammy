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

export function listWhitelist(): Promise<string[]> {
    return request("/admin/whitelist");
}

export async function invite(email: string): Promise<void> {
    await requestVoid("/admin/whitelist", { method: "POST", body: JSON.stringify({ email }) });
}

export async function removeWhitelisted(email: string): Promise<void> {
    await requestVoid("/admin/whitelist", { method: "DELETE", body: JSON.stringify({ email }) });
}
