// Types and endpoints for the artifacts API (src/services/web/handlers/artifact.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

import { request, requestVoid } from "@/shared/utils";

export type ArtifactKind = "design";

export interface Artifact {
    id: string;
    user_id: string;
    title: string;
    kind: ArtifactKind;
    created_at: string;
    updated_at: string;
}

// One row of GET /artifacts: the artifact plus its latest linked non-deleted
// conversation (null when no live chat points at it).
export interface ArtifactListItem extends Artifact {
    latest_conversation_id: string | null;
}

export function listArtifacts(): Promise<ArtifactListItem[]> {
    return request("/artifacts");
}

export function createArtifact(payload: { title: string; kind: ArtifactKind }): Promise<Artifact> {
    return request("/artifacts", { method: "POST", body: JSON.stringify(payload) });
}

export function getArtifact(id: string): Promise<Artifact> {
    return request(`/artifacts/${id}`);
}

export function updateArtifact(id: string, payload: { title: string }): Promise<Artifact> {
    return request(`/artifacts/${id}`, { method: "PATCH", body: JSON.stringify(payload) });
}

export function deleteArtifact(id: string): Promise<void> {
    return requestVoid(`/artifacts/${id}`, { method: "DELETE" });
}
