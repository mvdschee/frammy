// Object-URL cache for attachment images: one authenticated fetch per id,
// reused across re-renders (bounded to the last few messages' worth).
const MAX_CACHED = 20;
const cache = new Map<string, Promise<string>>();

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
