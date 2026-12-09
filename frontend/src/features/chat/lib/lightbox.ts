// Shared state for the attachment lightbox: any image in the chat opens the
// same fullscreen viewer (bigger version + download).
import { ref } from "vue";

export interface LightboxImage {
    url: string;
    filename: string;
}

export const lightboxImage = ref<LightboxImage | null>(null);

// `url` is a local blob: object URL created by attachments.ts; the stored
// media type decides the download's file extension.
export async function openLightbox(url: string, id: string): Promise<void> {
    const type = await resolveBlobType(url);
    const ext = type.startsWith("image/") ? type.slice("image/".length).replace("jpeg", "jpg") : "jpg";
    lightboxImage.value = { url, filename: `attachment-${id.slice(0, 8)}.${ext}` };
}

// Only blob: URLs are ever fetched — resolving one never leaves the browser.
// Anything else (unexpected input) skips the probe and gets the default ext.
function resolveBlobType(url: string): Promise<string> {
    const parsed = new URL(url, window.location.href);
    if (parsed.protocol !== "blob:") return Promise.resolve("");
    // foxguard: ignore[js/no-ssrf]
    return fetch(parsed)
        .then((res) => res.blob())
        .then((blob) => blob.type)
        .catch(() => "");
}

export function closeLightbox(): void {
    lightboxImage.value = null;
}
