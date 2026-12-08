import type { App } from "vue";
import { router } from "./router";
import { useAuth } from "@/features/auth/composables/useAuth";

// App-general plugins, registered before mount. Anything that bootstraps the
// app (router, future state/i18n plugins) joins here — main.ts stays a
// two-liner.
export function installPlugins(app: App): void {
    app.use(router);
    useAuth().startSessionWatch();
}
