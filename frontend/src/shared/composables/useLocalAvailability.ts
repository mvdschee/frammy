import { ref } from "vue";
import { ApiError } from "@/shared/utils";
import { listModels } from "@/features/admin/api/settings";

// Live reachability of the `local` provider. Its GET /models doubles
// as the health check: a failure means the operator's own server (Ollama /
// LM Studio) is unreachable. Callers drive the polling cadence; check() is
// guarded so overlapping polls don't pile up while a request hangs.
export function useLocalAvailability() {
    const online = ref<boolean | null>(null);
    let checking = false;
    let timer: number | null = null;

    async function check(): Promise<void> {
        if (checking) return;
        checking = true;
        try {
            await listModels("local");
            online.value = true;
        } catch (e) {
            // A rate-limit rejection says nothing about the local server;
            // keep the last known state instead of reporting a false outage.
            if (!(e instanceof ApiError && e.status === 429)) online.value = false;
        } finally {
            checking = false;
        }
    }

    function startPolling(intervalMs = 20000): void {
        if (timer !== null) return;
        void check();
        timer = window.setInterval(check, intervalMs);
    }

    function stopPolling(): void {
        if (timer !== null) {
            clearInterval(timer);
            timer = null;
        }
    }

    return { online, check, startPolling, stopPolling };
}
