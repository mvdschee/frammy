// Types and endpoints for the artifacts API (src/services/web/handlers/artifact.rs).
// Auth is cookie-based (httpOnly), so calls just send credentials.

import { request, requestVoid } from "@/shared/utils";
import { fetchAuthed } from "@/shared/authedFetch";

export type ArtifactKind = "design" | "design_system";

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

// One target of an artifact's outgoing links (GET /artifacts/{id}/links).
export interface ArtifactLinkTarget {
    id: string;
    title: string;
    kind: ArtifactKind;
}

// The artifact's outgoing links, in link order (live targets only).
export function listArtifactLinks(id: string): Promise<ArtifactLinkTarget[]> {
    return request(`/artifacts/${id}/links`);
}

// Links one artifact to another; re-adding an existing link is a no-op.
export function addArtifactLink(id: string, toId: string): Promise<void> {
    return requestVoid(`/artifacts/${id}/links`, { method: "POST", body: JSON.stringify({ to_id: toId }) });
}

// Removes one outgoing link; removing a missing link reads as not found.
export function removeArtifactLink(id: string, toId: string): Promise<void> {
    return requestVoid(`/artifacts/${id}/links/${toId}`, { method: "DELETE" });
}

// One artifact in the trash (the settings "recently deleted" section); the
// deleted_at timestamp is when the undo window started.
export interface TrashedArtifact {
    id: string;
    title: string;
    updated_at: string;
    deleted_at: string;
}

// The account's artifact trash, for the settings "recently deleted" section.
export function listTrashedArtifacts(): Promise<TrashedArtifact[]> {
    return request("/artifacts/trashed");
}

// Undoes one or several soft deletes (the toast's undo action).
export function restoreArtifacts(ids: string[]): Promise<void> {
    return requestVoid("/artifacts/restore", { method: "POST", body: JSON.stringify({ ids }) });
}

interface PreviewTokenResponse {
    token: string;
}

/**
 * Mints the short-lived preview token for the preview URL path. The opaque
 * sandbox iframe cannot rely on cookies for its cross-site asset requests
 * (Firefox omits them), so the token goes into the first path segment instead.
 */
export async function mintPreviewToken(id: string): Promise<string> {
    const res = await fetchAuthed(`/api/v1/artifacts/${id}/preview-token`, { method: "POST" });
    if (!res.ok) throw new Error(`API /artifacts/${id}/preview-token: ${res.status}`);
    const body = (await res.json()) as PreviewTokenResponse;
    return body.token;
}

/** Revokes the artifact's live preview token; safe to call fire-and-forget. */
export async function revokePreviewToken(id: string): Promise<void> {
    const res = await fetchAuthed(`/api/v1/artifacts/${id}/preview-token`, { method: "DELETE" });
    if (!res.ok) throw new Error(`API /artifacts/${id}/preview-token: ${res.status}`);
}

// One artboard on a design's canvas, positioned in CSS pixels relative to the
// canvas origin; `file` is a page path relative to the artifact root.
export interface CanvasArtboard {
    file: string;
    title: string;
    x: number;
    y: number;
    w: number;
    h: number;
}

// One text annotation laid out on a design's canvas.
export interface CanvasAnnotation {
    x: number;
    y: number;
    w?: number;
    maxW?: number;
    text: string;
    kind?: string;
}

// The parsed canvas document served at the preview route's `__canvas.json`.
export interface CanvasDocument {
    artboards: CanvasArtboard[];
    annotations: CanvasAnnotation[];
}

/**
 * Fetches a design's parsed canvas document through its preview token.
 * Resolves `null` when the design has no usable `canvas.json` (the studio then
 * keeps its single `index.html` frame).
 */
export async function getPreviewCanvas(id: string, token: string, bust: number): Promise<CanvasDocument | null> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; the app's own same-origin preview route with the preview token
    const res = await fetch(`/api/v1/artifacts/${id}/preview/${encodeURIComponent(token)}/__canvas.json?t=${bust}`, {
        cache: "no-store",
    });
    if (res.status === 404) return null;
    if (!res.ok) throw new Error(`API /artifacts/${id}/preview canvas: ${res.status}`);
    const body = (await res.json()) as CanvasDocument;
    return body.artboards.length ? body : null;
}
