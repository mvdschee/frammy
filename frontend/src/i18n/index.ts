import { ref } from "vue";
import en from "./lang/en.json";
import nl from "./lang/nl.json";

export type AcceptedLanguages = "en" | "nl";

type Resources = {
    [key in AcceptedLanguages]: typeof en;
};

// first entry is the default
export const supportedLanguages: AcceptedLanguages[] = ["en", "nl"];

const resources: Resources = { en, nl };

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

// Browser language detection (the nuxt pattern's accept-language step).
const browserLang = navigator.language.split(",")[0].split("-")[0] as AcceptedLanguages;
if (supportedLanguages.includes(browserLang)) language.value = browserLang;

export function useLang() {
    return language;
}

export function setLang(lang: AcceptedLanguages): void {
    language.value = lang;
}

export function t(keys: string): string {
    return extractTranslation(keys, language.value);
}
