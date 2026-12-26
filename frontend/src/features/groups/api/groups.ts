// Types and endpoints for the chat groups API (src/services/web/handlers/group.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

import { request, requestVoid } from "@/shared/utils";

// A group is a plain named sidebar folder of chats: no shared context or files.
export interface Group {
    id: string;
    user_id: string;
    name: string;
    created_at: string;
    updated_at: string;
}

export function listGroups(): Promise<Group[]> {
    return request("/groups");
}

export function createGroup(payload: { name: string }): Promise<Group> {
    return request("/groups", { method: "POST", body: JSON.stringify(payload) });
}

export function updateGroup(id: string, payload: { name: string }): Promise<Group> {
    return request(`/groups/${id}`, { method: "PATCH", body: JSON.stringify(payload) });
}

export function deleteGroup(id: string): Promise<void> {
    return requestVoid(`/groups/${id}`, { method: "DELETE" });
}
