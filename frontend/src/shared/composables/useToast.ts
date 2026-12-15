import { ref } from "vue";

// Module-level toast queue, the same pattern as the i18n language ref: any
// component calls the helpers, and ToastHost renders the list once from the
// app shell. Actions confirm success or failure here when the inline state
// around them is not the feedback (deletes, saves behind a button).
export type ToastTone = "success" | "error";

export interface ToastItem {
    id: number;
    tone: ToastTone;
    // i18n key; ToastHost renders it through t(), so the wording follows the
    // active language.
    key: string;
}

const toasts = ref<ToastItem[]>([]);
let nextId = 0;

const SUCCESS_MS = 2500;
const ERROR_MS = 6000;
const MAX_STACK = 3;

function push(tone: ToastTone, key: string, timeoutMs: number): void {
    const id = nextId++;
    toasts.value = [...toasts.value, { id, tone, key }].slice(-MAX_STACK);
    window.setTimeout(() => dismissToast(id), timeoutMs);
}

export function toastSuccess(key: string): void {
    push("success", key, SUCCESS_MS);
}

export function toastError(key: string): void {
    push("error", key, ERROR_MS);
}

export function dismissToast(id: number): void {
    toasts.value = toasts.value.filter((toast) => toast.id !== id);
}

export function useToasts() {
    return toasts;
}
