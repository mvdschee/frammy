// Authenticated fetch with one recovery retry for an expired access cookie:
// the session watch refreshes on activity, but a request right after an idle
// stretch can still hit 401. Keeping this in shared lets every feature reuse it.
import { ApiError } from "@/shared/utils";
import { useAuth } from "@/features/auth/composables/useAuth";

export async function fetchAuthed(url: string, init: RequestInit): Promise<Response> {
    // foxguard: ignore[js/no-ssrf]
    // browser API client; every call is the app's own same-origin `/api/v1`
    const send = () => fetch(url, { credentials: "same-origin", ...init });
    let res = await send();
    if (res.status === 401 && (await useAuth().recover())) {
        res = await send();
    }
    return res;
}

/** Multipart upload of one file to a same-origin API path. Plain fetch: the
 * JSON Content-Type `request()` forces would break the multipart boundary. */
export async function uploadFile<T>(path: string, file: File): Promise<T> {
    const form = new FormData();
    form.append("file", file);
    const res = await fetchAuthed(`/api/v1${path}`, { method: "POST", body: form });
    if (!res.ok) {
        throw new ApiError(path, res.status);
    }
    return (await res.json()) as T;
}
