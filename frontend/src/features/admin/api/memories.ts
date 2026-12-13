// Types and endpoints for the account's memory files: a markdown tree the
// chat agent writes (save_memory tool) and the account edits here. Backend:
// src/services/web/handlers/memories.rs.
import { request, requestVoid } from "@/shared/utils";

// --- Wire shapes (mirror the core models) ---

export interface MemoryFileDto {
    // Relative to the memories root: "people/jane.md".
    path: string;
    content: string;
    updated_at: string;
}

// --- Memory files ---

export function listMemories(): Promise<MemoryFileDto[]> {
    return request("/user/memories");
}

// Creates or updates one memory file.
export function saveMemory(path: string, content: string): Promise<MemoryFileDto> {
    return request(`/user/memories/${path.split("/").map(encodeURIComponent).join("/")}`, {
        method: "PUT",
        body: JSON.stringify({ content }),
    });
}

export async function deleteMemory(path: string): Promise<void> {
    await requestVoid(`/user/memories/${path.split("/").map(encodeURIComponent).join("/")}`, {
        method: "DELETE",
    });
}
