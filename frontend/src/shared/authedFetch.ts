// Authenticated fetch with one recovery retry for an expired access cookie:
// the session watch refreshes on activity, but a request right after an idle
// stretch can still hit 401. Keeping this in shared lets every feature reuse it.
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
