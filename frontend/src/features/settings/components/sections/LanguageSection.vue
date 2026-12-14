<template>
    <section class="language">
        <h3 class="block-title">{{ t("settings.languageTitle") }}</h3>
        <p class="hint">{{ t("settings.languageHint") }}</p>

        <details ref="picker" class="dropdown">
            <summary class="trigger" :aria-label="t('settings.languageTitle')">
                <span class="current">{{ languageName(current) }}</span>
                <svg class="chev" viewBox="0 0 16 16" aria-hidden="true">
                    <path
                        d="m4 6 4 4 4-4"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1.5"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                    />
                </svg>
            </summary>
            <div class="panel" role="listbox" :aria-label="t('settings.languageTitle')">
                <button
                    v-for="code in supportedLanguages"
                    :key="code"
                    type="button"
                    role="option"
                    :aria-selected="code === current"
                    class="item"
                    :class="{ active: code === current }"
                    @click="save(code)"
                >
                    <span class="name">{{ languageName(code) }}</span>
                    <svg v-if="code === current" class="check" viewBox="0 0 16 16" aria-hidden="true">
                        <path
                            d="M3 8.5 6.5 12 13 4.5"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                        />
                    </svg>
                </button>
            </div>
        </details>
    </section>
</template>

<script lang="ts" setup>
import { onMounted, onUnmounted, ref } from "vue";
import { supportedLanguages, useLang, type AcceptedLanguages } from "@/i18n";
import { t } from "@/i18n";
import { saveUserLanguage } from "@/features/settings/api/userSettings";

// The interface language, stored on the account like every other preference:
// the pick follows the user to every device, the browser language only
// covers visitors and accounts that never made a pick.
const language = useLang();
const current = ref<AcceptedLanguages>(language.value);

const picker = ref<HTMLDetailsElement | null>(null);

// Native option lists are styled by the OS, which cannot honor the design
// system, so the picker is a details/panel pair like the model picker.
function languageName(code: AcceptedLanguages): string {
    return new Intl.DisplayNames([code], { type: "language" }).of(code) ?? code;
}

async function save(code: AcceptedLanguages): Promise<void> {
    current.value = code;
    closePicker();
    try {
        await saveUserLanguage(code);
    } catch {
        // The pick is applied locally first; a failed write leaves the
        // server holding the previous language.
    }
}

function closePicker(): void {
    if (picker.value) picker.value.open = false;
}

function onDocumentClick(event: MouseEvent): void {
    if (picker.value?.open && !picker.value.contains(event.target as Node)) closePicker();
}

function onKeydown(event: KeyboardEvent): void {
    if (event.key === "Escape" && picker.value?.open) {
        closePicker();
        picker.value.querySelector("summary")?.focus();
    }
}

// The panel closes predictably: Escape (focus back on the trigger) and
// clicks outside it, same as the model picker.
onMounted(() => {
    document.addEventListener("click", onDocumentClick);
    document.addEventListener("keydown", onKeydown);
});
onUnmounted(() => {
    document.removeEventListener("click", onDocumentClick);
    document.removeEventListener("keydown", onKeydown);
});
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.8rem;
}

.dropdown {
    position: relative;
    max-width: 16rem;
}

.trigger {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    list-style: none;
    cursor: pointer;
    padding: 0.55rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 0.55rem;
    background: var(--bg);
    color: var(--text);
    font-size: 0.9rem;
    user-select: none;

    &::-webkit-details-marker {
        display: none;
    }

    &:hover,
    &:focus-visible {
        border-color: var(--accent);
        outline: none;
    }

    .current {
        flex: 1;
        text-align: left;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .chev {
        flex-shrink: 0;
        width: 0.9rem;
        height: 0.9rem;
        color: var(--muted);
        transition: transform 0.12s ease;
    }
}

.dropdown[open] .chev {
    transform: rotate(180deg);
}

.panel {
    position: absolute;
    top: calc(100% + 0.4rem);
    left: 0;
    z-index: 10;
    width: 100%;
    padding: 0.4rem;
    border: 1px solid var(--border);
    border-radius: 0.9rem;
    background: var(--raised);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);
}

.item {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    width: 100%;
    padding: 0.5rem 0.65rem;
    border: none;
    border-radius: 0.55rem;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    text-align: left;
    cursor: pointer;

    &:hover,
    &:focus-visible {
        background: var(--hover, rgba(255, 255, 255, 0.06));
        outline: none;
    }

    .name {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .check {
        flex-shrink: 0;
        width: 1rem;
        height: 1rem;
        color: var(--accent);
    }

    &.active .name {
        font-weight: 600;
    }
}

// 16px on phones: iOS Safari zooms the viewport on focus otherwise
@media all and (max-width: variables.$s) {
    .trigger,
    .item {
        font-size: 1rem;
    }
}
</style>
