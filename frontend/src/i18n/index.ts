import { ref } from "vue";
import en from "./lang/en.json";
import id from "./lang/id.json";
import nl from "./lang/nl.json";

export type AcceptedLanguages = "en" | "id" | "nl";

type Resources = {
    [key in AcceptedLanguages]: typeof en;
};

// first entry is the default
export const supportedLanguages: AcceptedLanguages[] = ["en", "id", "nl"];

const resources: Resources = { en, id, nl };

const language = ref<AcceptedLanguages>("en");

// Dot-path lookup into the nested resource (`chat.send`); a missing key
// returns the key itself, so a typo is visible on screen.
function extractTranslation(keys: string, lang: AcceptedLanguages): string {
    const resource = resources[lang];
    if (!resource) {
        console.warn(`translation: ${lang} is not supported`);
        return keys;
    }

    let index = resource as unknown as Record<string, unknown>;
    for (const key of keys.split(".")) {
        const value = index[key];
        if (typeof value === "string") return value;
        if (typeof value === "object" && value !== null) {
            index = value as Record<string, unknown>;
        } else {
            console.warn(`translation: missing key ${keys} for ${lang}`);
            return keys;
        }
    }
    return keys;
}

// The pick, as this client last knew it. No localStorage: the account's
// settings document is the source of truth, and the router guard applies it
// (applyUserSettings) before the first render.
let stored: AcceptedLanguages | null = null;

// Browser language detection (the nuxt pattern's accept-language step):
// the fallback for visitors and accounts that never made a pick.
function browserLanguage(): AcceptedLanguages {
    const lang = navigator.language.split(",")[0].split("-")[0] as AcceptedLanguages;
    return supportedLanguages.includes(lang) ? lang : "en";
}

export function useLang() {
    return language;
}

// Sets the active language and remembers the choice, so the settings UI
// reads the current value back the way it reads any other stored pick.
export function changeLanguage(lang: AcceptedLanguages): void {
    stored = lang;
    language.value = lang;
}

// The account's stored language when there is one, else the browser's.
export function currentLanguage(): AcceptedLanguages {
    return stored ?? browserLanguage();
}

// Back to the browser's language: on logout the stored pick belongs to the
// account that just left, and an account without a pick of its own must not
// inherit it (applyUserSettings only changes the language when one is set).
export function resetStoredLanguage(): void {
    stored = null;
    language.value = browserLanguage();
}

export function t(keys: string): string {
    return extractTranslation(keys, language.value);
}
