import { ref } from "vue";
import { listModels } from "@/features/admin/api/settings";

// Live reachability of the keyless `local` provider. Its GET /models doubles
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
        } catch {
            online.value = false;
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
