// Object-URL cache for attachment images: one authenticated fetch per id,
// reused across re-renders (bounded to the last few messages' worth).
const MAX_CACHED = 20;
const cache = new Map<string, Promise<string>>();

// Stored media types that render as image thumbnails; everything else is a
// downloadable file chip (SVG is served as a download, never inline).
const INLINE_IMAGE_TYPES = new Set(["image/jpeg", "image/png", "image/gif", "image/webp", "image/bmp", "image/tiff"]);

export function isImageAttachment(mediaType: string): boolean {
    return INLINE_IMAGE_TYPES.has(mediaType);
}

export function attachmentUrl(id: string): Promise<string> {
    let url = cache.get(id);
    if (!url) {
        // foxguard: ignore[js/no-ssrf]
        // same-origin GET of the app's own attachment endpoint (cookie auth)
        url = fetch(`/api/v1/attachments/${id}`, { credentials: "same-origin" }).then(async (res) => {
            if (!res.ok) throw new Error(`API attachments/${id}: ${res.status}`);
            const objectUrl = URL.createObjectURL(await res.blob());
            return objectUrl;
        });
        // A failed fetch must not stay cached (it would poison the id for the
        // whole session): drop it so the next render retries.
        url.catch(() => cache.delete(id));
        cache.set(id, url);
        if (cache.size > MAX_CACHED) {
            const oldest = cache.keys().next().value;
            if (oldest) cache.delete(oldest);
        }
    }
    return url;
}

// Downloads one file attachment by its stored id and upload name.
export async function downloadAttachment(id: string, name: string): Promise<void> {
    await downloadFile(`/api/v1/attachments/${id}`, name);
}

// Downloads one file-card target: workspace files the model shared via
// `share_file`, served by the app's own workspace-file endpoint (cookie auth).
export async function downloadFile(url: string, name: string): Promise<void> {
    // foxguard: ignore[js/no-ssrf]
    const res = await fetch(url, { credentials: "same-origin" });
    if (!res.ok) throw new Error(`API ${url}: ${res.status}`);
    const objectUrl = URL.createObjectURL(await res.blob());
    const anchor = document.createElement("a");
    anchor.href = objectUrl;
    anchor.download = name;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(objectUrl);
}
