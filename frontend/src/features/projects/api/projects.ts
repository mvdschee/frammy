// Types and endpoints for the projects API (src/services/web/handlers/project.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

import { request, requestVoid } from "@/shared/utils";
import { fetchAuthed, uploadFile } from "@/shared/authedFetch";

export interface Project {
    id: string;
    user_id: string;
    title: string;
    // Short summary under the title; null = none.
    description: string | null;
    // Injected into every chat in the project in addition to the account
    // instruction; null = no project instruction.
    instruction: string | null;
    created_at: string;
    updated_at: string;
}

// One file in the project's shared working folder (written by its chats).
export interface ProjectFileEntry {
    path: string;
    size: number;
}

export function listProjects(): Promise<Project[]> {
    return request("/projects");
}

export function createProject(payload: { title: string }): Promise<Project> {
    return request("/projects", { method: "POST", body: JSON.stringify(payload) });
}

export function getProject(id: string): Promise<Project> {
    return request(`/projects/${id}`);
}

// `description` and `instruction` are double options: absent = leave
// unchanged, null or "" = clear, a value = set.
export function updateProject(
    id: string,
    payload: { title?: string; description?: string | null; instruction?: string | null },
): Promise<Project> {
    return request(`/projects/${id}`, { method: "PATCH", body: JSON.stringify(payload) });
}

export function deleteProject(id: string): Promise<void> {
    return requestVoid(`/projects/${id}`, { method: "DELETE" });
}

export function listProjectFiles(id: string): Promise<ProjectFileEntry[]> {
    return request(`/projects/${id}/files`);
}

// Uploads one file into the project's shared folder under its file name.
export function uploadProjectFile(id: string, file: File): Promise<ProjectFileEntry> {
    return uploadFile<ProjectFileEntry>(`/projects/${id}/files`, file);
}

// Downloads one shared project file: same-origin GET with cookie auth, turned
// into a browser download (mirrors the chat file-card download).
export async function downloadProjectFile(projectId: string, path: string): Promise<void> {
    const encoded = path.split("/").map(encodeURIComponent).join("/");
    // foxguard: ignore[js/no-ssrf]
    // same-origin GET of the app's own project file endpoint (cookie auth)
    const res = await fetchAuthed(`/api/v1/projects/${projectId}/files/${encoded}`, {});
    if (!res.ok) throw new Error(`API projects/${projectId}/files: ${res.status}`);
    const objectUrl = URL.createObjectURL(await res.blob());
    const anchor = document.createElement("a");
    anchor.href = objectUrl;
    anchor.download = path.split("/").pop() ?? "file";
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(objectUrl);
}
