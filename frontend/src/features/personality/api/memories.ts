// Types and endpoints for the account's memory files: a markdown tree the
// chat agent writes (save_memory tool) and the account edits here. Backend:
// src/services/web/handlers/memories.rs.
import { ApiError, request, requestVoid } from "@/shared/utils";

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

// One memory file in the trash (the settings "recently deleted" section).
export interface TrashedMemoryDto {
    path: string;
    deleted_at: string;
}

// The account's memory trash, for the settings "recently deleted" section.
export function listTrashedMemories(): Promise<TrashedMemoryDto[]> {
    return request("/user/memories/trashed");
}

// Moves the newest trash copy of the path back into place (the undo action).
export function restoreMemory(path: string): Promise<void> {
    return requestVoid("/user/memories/restore", {
        method: "POST",
        body: JSON.stringify({ path }),
    });
}

// --- Import / export ---

// One file the import left out, and why.
export interface ImportSkippedDto {
    path: string;
    reason: string;
}

// The import's outcome: what landed, what was skipped. Backend: the core
// ImportReport (path/content/updated_at per file).
export interface ImportReportDto {
    imported: MemoryFileDto[];
    skipped: ImportSkippedDto[];
}

// Bulk-imports markdown files picked on the client (another AI provider's
// export). The server maps each path into the memory tree and reports skips.
export function importMemories(files: { path: string; content: string }[]): Promise<ImportReportDto> {
    return request("/user/memories/import", {
        method: "POST",
        body: JSON.stringify({ files }),
    });
}

// Downloads the memory tree as a zip of markdown files. Blob response, so a
// plain fetch instead of `request` (which force-parses JSON).
export async function exportMemories(): Promise<Blob> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; same-origin `/api/v1` with session cookies
    const res = await fetch("/api/v1/user/memories/export", { credentials: "same-origin" });
    if (!res.ok) {
        throw new ApiError("/user/memories/export", res.status);
    }
    return await res.blob();
}

// --- Background extraction status ---

// When the background memory extraction job last ran and last succeeded;
// all null when it has never run. Backend: core MemoryRunStatus.
export interface MemoryRunStatusDto {
    last_success_at: string | null;
    last_attempt_at: string | null;
    last_error: string | null;
}

export function memoryRuns(): Promise<MemoryRunStatusDto> {
    return request("/user/memories/runs");
}
