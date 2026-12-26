import { ref } from "vue";

// The settings modal lives in the app shell, but other pages (the project
// page's "View memory" row) need to open it at a specific section.
export type SettingsSection = "general" | "account" | "tasks" | "instruction" | "trash" | "keys" | "usage" | "admin";

const open = ref(false);
const section = ref<SettingsSection>("general");

export function openSettings(target: SettingsSection = "general"): void {
    section.value = target;
    open.value = true;
}

export function useSettingsModal() {
    return { open, section, openSettings };
}
