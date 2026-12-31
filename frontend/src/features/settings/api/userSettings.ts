import { ref } from "vue";
import { changeLanguage, resetStoredLanguage, type AcceptedLanguages } from "@/i18n";
import { request, requestVoid } from "@/shared/utils";

// App-wide settings, shared across features (not scoped to one slice): the
// model settings new conversations start on. In memory only — the server is
// the source of truth, so the settings follow the account to every device.
export interface ModelSettings {
    provider: string;
    model: string;
    effort: string;
}

// The account's own settings document (GET/PUT /user/settings): the user's
// pick plus account-level choices. Additive fields, same as the instance
// document.
export interface UserSettingsDto {
    default_model: ModelSettings | null;
    welcome_dismissed: boolean;
    // The user's global system instruction, injected into every chat; null
    // or blank = none.
    system_instruction?: string | null;
    // The user's interface language; null = follow the browser.
    language?: string | null;
    // Allow automatic background compacting; the server omits it when off
    // (the default), so readers fall back to false.
    background_compaction?: boolean;
    // Run the background tasks (compaction, chat titles, instruction
    // gathering) on the local provider's model; the server omits it when off
    // (the default), so readers fall back to false.
    local_tasks?: boolean;
    // Allow automatic background memory extraction; the server omits it when
    // off (the default), so readers fall back to false.
    background_memories?: boolean;
}

// Scalar part of the instance settings document, declared locally so this
// module does not depend on the admin feature.
interface InstanceDefaultsDto {
    // The server's shape: effort null = the provider's default.
    default_model: { provider: string; model: string; effort: string | null } | null;
    providers: { provider: string; default_model: string | null; zero_retention?: boolean }[];
}

const provider = ref("");
const model = ref("");
// Reasoning effort sent with every message; "" = the provider's default.
const effort = ref("");
// Whether the admin has chosen the instance default model; drives the
// welcome gate.
const hasInstanceDefault = ref(false);
// Whether this account dismissed the welcome form ("skip for now").
const welcomeDismissed = ref(false);
// Providers the admin flagged as NOT zero-retention. A provider missing from
// the instance document defaults to zero-retention on (the server does the
// same), so only the explicit offs are tracked.
const zdrOff = ref<Set<string>>(new Set());

// Whether a provider keeps request data (admin flagged zero-retention off).
// Drives the private-chat warning: privacy is only as good as the provider.
export function providerKeepsData(providerId: string): boolean {
    return zdrOff.value.has(providerId);
}

function setModelSettings(next: ModelSettings): void {
    provider.value = next.provider;
    model.value = next.model;
    effort.value = next.effort;
}

export function useSettings() {
    return { provider, model, effort, hasInstanceDefault, welcomeDismissed, setModelSettings };
}

// Reflects the instance document: whether a default model is chosen, and the
// fallback for accounts that never picked — the admin's default model, else
// the first provider with a pre-selected model (the same seed rule the admin
// forms use).
export function applyInstanceSettings(instance: InstanceDefaultsDto): void {
    hasInstanceDefault.value = Boolean(instance.default_model?.provider && instance.default_model?.model);
    zdrOff.value = new Set(instance.providers.filter((p) => p.zero_retention === false).map((p) => p.provider));

    const fallback = instance.default_model
        ? {
              provider: instance.default_model.provider,
              model: instance.default_model.model,
              effort: instance.default_model.effort ?? "",
          }
        : firstDefault(instance.providers);
    if (fallback) setModelSettings(fallback);
}

function firstDefault(providers: { provider: string; default_model: string | null }[]): ModelSettings | null {
    const first = providers.find((p) => p.default_model);
    return first?.default_model ? { provider: first.provider, model: first.default_model, effort: "" } : null;
}

// The account's document as this session knows it, so writers PUT the whole
// document without a re-read; the load fills it, the writers extend it.
const doc = ref<UserSettingsDto>({ default_model: null, welcome_dismissed: false });

// Wipes every module-level pick this session holds. Called on logout: an
// account switch must not serve the previous account's settings and — worse —
// writers PUT the whole doc, so a stale one would copy that account's
// settings onto the next one's account.
export function resetSessionState(): void {
    doc.value = { default_model: null, welcome_dismissed: false };
    provider.value = "";
    model.value = "";
    effort.value = "";
    hasInstanceDefault.value = false;
    welcomeDismissed.value = false;
    zdrOff.value = new Set();
    resetStoredLanguage();
}

// Reflects the account's own document; the pick wins over the instance
// fallback, so it must be applied after applyInstanceSettings.
export function applyUserSettings(server: UserSettingsDto): void {
    doc.value = server;
    welcomeDismissed.value = server.welcome_dismissed;
    if (server.default_model) {
        setModelSettings({ ...server.default_model, effort: server.default_model.effort ?? "" });
    }
    const language = server.language;
    if (language) {
        changeLanguage(language as AcceptedLanguages);
    }
}

// Reads the account's document from the server.
export async function getUserSettings(): Promise<UserSettingsDto> {
    return request<UserSettingsDto>("/user/settings");
}

// Loads the account's document from the server into memory.
export async function loadUserSettings(): Promise<void> {
    applyUserSettings(await getUserSettings());
}

// Persists the pick.
export async function saveUserSettings(next: ModelSettings): Promise<void> {
    setModelSettings(next);
    await putUserSettings({ ...doc.value, default_model: next });
}

// Persists the welcome dismissal on the account, so no device of this
// account sees the form again.
export async function dismissWelcome(): Promise<void> {
    welcomeDismissed.value = true;
    await putUserSettings({ ...doc.value, welcome_dismissed: true });
}

// Persists the system instruction; blank clears it. Returns the stored
// value, for the caller's editor.
export async function saveSystemInstruction(instruction: string): Promise<void> {
    const value = instruction.trim() || null;
    await putUserSettings({ ...doc.value, system_instruction: value ?? undefined });
}

// Reads the stored system instruction.
export function systemInstruction(): string {
    return doc.value.system_instruction ?? "";
}

// Whether this account allows automatic background compacting; off is the
// default and is not stored.
export function backgroundCompaction(): boolean {
    return doc.value.background_compaction ?? false;
}

// Persists the allow/deny for automatic background compacting: idle
// conversations over the soft cap get summarized by the compaction model.
export async function saveBackgroundCompaction(on: boolean): Promise<void> {
    await putUserSettings({ ...doc.value, background_compaction: on });
}

// Whether this account runs the background tasks on the local provider's
// model; off is the default and is not stored.
export function localTasks(): boolean {
    return doc.value.local_tasks ?? false;
}

// Persists the run-tasks-locally choice: compaction, chat titles and
// instruction gathering then always pick the local provider's task model (no
// fallback to a paid provider).
export async function saveLocalTasks(on: boolean): Promise<void> {
    await putUserSettings({ ...doc.value, local_tasks: on });
}

// Whether this account allows automatic background memory extraction; off is
// the default and is not stored.
export function backgroundMemories(): boolean {
    return doc.value.background_memories ?? false;
}

// Persists the allow/deny for automatic background memory extraction: the
// task model reads the account's new messages once a day (every few days on
// a paid provider) and updates the memory files.
export async function saveBackgroundMemories(on: boolean): Promise<void> {
    await putUserSettings({ ...doc.value, background_memories: on });
}

// Persists the interface language on the account, so every device opens in
// it. The pick is authoritative from here on: it overwrites the browser
// language the i18n module started on.
export async function saveUserLanguage(language: AcceptedLanguages): Promise<void> {
    changeLanguage(language);
    await putUserSettings({ ...doc.value, language: language });
}

async function putUserSettings(next: UserSettingsDto): Promise<void> {
    doc.value = next;
    await requestVoid("/user/settings", { method: "PUT", body: JSON.stringify(next) });
}
