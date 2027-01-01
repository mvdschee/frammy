// Reader for a design system's `manifest.json`, the card index the studio
// gallery shows. The file is written by the model and served by the preview
// route; parsing is tolerant, and anything unusable reads as "no gallery".

export interface ManifestCard {
    file: string;
    title: string;
    group: string;
    summary?: string;
    height?: number;
}

export interface DesignSystemManifest {
    name?: string;
    cards: ManifestCard[];
}

// Frame height when a card declares none.
export const DEFAULT_CARD_HEIGHT = 360;

// Turns a parsed JSON value into a manifest, keeping cards with a file and a
// title and ignoring everything else.
export function parseManifest(raw: unknown): DesignSystemManifest | null {
    if (!raw || typeof raw !== "object") return null;
    const data = raw as Record<string, unknown>;
    if (!Array.isArray(data.cards)) return null;

    const cards: ManifestCard[] = [];
    for (const entry of data.cards) {
        if (!entry || typeof entry !== "object") continue;
        const record = entry as Record<string, unknown>;
        const file = typeof record.file === "string" ? record.file.trim().replace(/^\.?\//, "") : "";
        const title = typeof record.title === "string" ? record.title.trim() : "";
        if (!file || !title) continue;
        const group = typeof record.group === "string" && record.group.trim() ? record.group.trim() : title;
        const summary = typeof record.summary === "string" && record.summary.trim() ? record.summary.trim() : undefined;
        const height =
            typeof record.height === "number" && Number.isFinite(record.height) && record.height > 0
                ? Math.round(record.height)
                : undefined;
        cards.push({ file, title, group, summary, height });
    }
    if (cards.length === 0) return null;

    const name = typeof data.name === "string" && data.name.trim() ? data.name.trim() : undefined;
    return { name, cards };
}

// Fetches `manifest.json` through the preview base URL (the same token path
// the frames use). Any failure, a missing file included, is "no gallery".
export async function fetchManifest(baseUrl: string, bust: number): Promise<DesignSystemManifest | null> {
    try {
        // foxguard: ignore[js/no-ssrf]
        // browser API client; `baseUrl` is the app's own same-origin
        // `/api/v1/artifacts/{id}/preview/{token}/` path
        const res = await fetch(`${baseUrl}manifest.json?t=${bust}`, { credentials: "same-origin" });
        if (!res.ok) return null;
        return parseManifest(await res.json());
    } catch {
        return null;
    }
}
