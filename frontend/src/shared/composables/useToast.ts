import { ref } from "vue";

// Module-level toast queue, the same pattern as the i18n language ref: any
// component calls the helpers, and ToastHost renders the list once from the
// app shell. Actions confirm success or failure here when the inline state
// around them is not the feedback (deletes, saves behind a button).
export type ToastTone = "success" | "error";

export interface ToastAction {
    // i18n key of the button label (e.g. the undo button).
    labelKey: string;
    // Runs once when the button is clicked; the toast then dismisses.
    run: () => void;
}

export interface ToastItem {
    id: number;
    tone: ToastTone;
    // i18n key; ToastHost renders it through t(), so the wording follows the
    // active language.
    key: string;
    // Pre-resolved display text (a t() key with its placeholders filled in).
    // Set when the wording carries a count; it wins over `key`.
    text?: string;
    action?: ToastAction;
    // Set when the toast carries an action: ToastHost draws a countdown bar
    // of this length, so the user can see the window closing.
    durationMs?: number;
}

const toasts = ref<ToastItem[]>([]);
let nextId = 0;

const SUCCESS_MS = 2500;
const ERROR_MS = 6000;
const MAX_STACK = 3;

// The delete-undo window. The server keeps the data longer (the purge job's
// 24h retention); this is the offer the toast makes.
export const UNDO_MS = 15000;

function push(toast: ToastItem, timeoutMs: number): void {
    toasts.value = [...toasts.value, toast].slice(-MAX_STACK);
    window.setTimeout(() => dismissToast(toast.id), timeoutMs);
}

function pushTone(tone: ToastTone, key: string, timeoutMs: number): void {
    push({ id: nextId++, tone, key }, timeoutMs);
}

export function toastSuccess(key: string): void {
    pushTone("success", key, SUCCESS_MS);
}

export function toastError(key: string): void {
    pushTone("error", key, ERROR_MS);
}

// Success toast with an action button (the delete-undo pattern): the text
// says what happened, the button undoes it, and both live 15 seconds. The
// text arrives pre-resolved (`t(key).replace(...)` at the caller) because
// the wording can carry a count.
export function toastUndo(text: string, labelKey: string, run: () => void): void {
    push({ id: nextId++, tone: "success", key: "", text, action: { labelKey, run }, durationMs: UNDO_MS }, UNDO_MS);
}

// Runs a toast's action and closes the toast in the same click.
export function runToastAction(toast: ToastItem): void {
    dismissToast(toast.id);
    toast.action?.run();
}

export function dismissToast(id: number): void {
    toasts.value = toasts.value.filter((toast) => toast.id !== id);
}

export function useToasts() {
    return toasts;
}
