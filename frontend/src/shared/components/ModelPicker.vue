<template>
    <details ref="picker" class="picker" :class="{ inline }" @toggle="onToggle">
        <summary class="trigger">
            <span class="model">{{ model || t("settings.modelPlaceholder") }}</span>
            <span v-if="model" class="effort">{{ effort || "—" }}</span>
        </summary>
        <div class="panel">
            <div class="list">
                <template v-for="p in enabledProviders" :key="p">
                    <p class="group">
                        {{ p }}
                        <span
                            v-if="p === 'local' && localOnline !== null"
                            class="status"
                            :class="{ off: !localOnline }"
                        >
                            <span class="dot" aria-hidden="true" />
                            {{ localOnline ? t("settings.online") : t("settings.offline") }}
                        </span>
                    </p>
                    <button
                        v-for="m in modelsFor(p)"
                        :key="m"
                        type="button"
                        class="item"
                        :class="{ active: provider === p && model === m }"
                        @click="pickModel(p, m)"
                    >
                        <span class="name">{{ m }}</span>
                        <svg v-if="provider === p && model === m" class="check" viewBox="0 0 16 16" aria-hidden="true">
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
                </template>
                <p v-if="enabledProviders.length === 0" class="group">{{ t("settings.modelPlaceholder") }}</p>
            </div>
            <hr />
            <div class="item effort-host" :class="{ open: effortOpen }" @click="toggleEffort">
                <span class="name">{{ t("settings.effortShort") }}</span>
                <span class="value">
                    {{ effort || "—" }}
                    <svg class="chev" viewBox="0 0 16 16" aria-hidden="true">
                        <path
                            d="m6 4 4 4-4 4"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.5"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                        />
                    </svg>
                </span>
                <div class="submenu">
                    <button
                        v-for="e in EFFORTS"
                        :key="e"
                        type="button"
                        class="item"
                        :class="{ active: effort === e }"
                        @click="setEffort(e)"
                    >
                        <span class="name">{{ e }}</span>
                        <span v-if="e === 'medium'" class="badge">{{ t("settings.recommended") }}</span>
                        <svg v-if="effort === e" class="check" viewBox="0 0 16 16" aria-hidden="true">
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
            </div>
        </div>
    </details>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref } from "vue";
import { saveUserSettings, useSettings } from "@/features/settings/api/userSettings";
import { BREAKPOINTS } from "@/shared/config/breakpoints";
import { useLocalAvailability } from "@/shared/composables/useLocalAvailability";
import type { ModelSettings } from "@/features/settings/api/userSettings";
import { t } from "@/i18n";
import { getSettings, type SettingsDto } from "@/features/admin/api/settings";

const EFFORTS = ["minimal", "low", "medium", "high", "xhigh", "max"] as const;

// Without a conversation the picker edits the shared settings (the account
// default, saved on the server); with `selection` it shows that controlled
// value and emits `change` without saving — the hero's pick for the upcoming
// chat. With a conversation, it edits that conversation's settings and
// reports the change upward for persistence. `inline` is for the settings
// modal: the panel opens downward and effort picks expand inline, so nothing
// overflows the modal's clip.
const props = defineProps<{
    conversation?: { provider: string; model: string; effort: string | null } | null;
    selection?: ModelSettings | null;
    inline?: boolean;
}>();
const emit = defineEmits<{ change: [next: ModelSettings] }>();

const { provider: sharedProvider, model: sharedModel, effort: sharedEffort } = useSettings();

const provider = computed(() => props.conversation?.provider ?? props.selection?.provider ?? sharedProvider.value);
const model = computed(() => props.conversation?.model ?? props.selection?.model ?? sharedModel.value);
const effort = computed(() => props.conversation?.effort ?? props.selection?.effort ?? sharedEffort.value);

function apply(next: ModelSettings): void {
    if (props.conversation || props.selection) {
        emit("change", next);
        return;
    }
    // The pick is account state on the server, so every device starts on it.
    // Applied locally first: the picker must not wait on the round-trip.
    void saveUserSettings(next).catch(() => undefined);
}

// The allowed set comes from the server; the picker only offers those.
const settings = ref<SettingsDto | null>(null);

void (async () => {
    try {
        settings.value = await getSettings();
    } catch {
        settings.value = null; // fall back to free choice
    }
})();

const enabledProviders = computed(
    () => settings.value?.providers.filter((p) => p.enabled).map((p) => p.provider) ?? [],
);

function modelsFor(id: string): string[] {
    return settings.value?.providers.find((p) => p.provider === id)?.models ?? [];
}

// While the picker is open, the local provider's reachability is
// polled so the user sees "Offline" on its group before picking a model that
// cannot answer (the laptop server may be asleep). Models stay selectable.
const { online: localOnline, startPolling, stopPolling } = useLocalAvailability();

function onToggle(): void {
    effortOpen.value = false;
    if (picker.value?.open && enabledProviders.value.includes("local")) {
        startPolling();
    } else {
        stopPolling();
    }
}

function pickModel(id: string, m: string): void {
    apply({ provider: id, model: m, effort: effort.value });
    closePicker();
    picker.value?.querySelector("summary")?.focus();
}

function setEffort(e: string): void {
    apply({ provider: provider.value, model: model.value, effort: e });
    effortOpen.value = false;
    closePicker();
    picker.value?.querySelector("summary")?.focus();
}

// Touch has no hover: the effort row opens its submenu on tap instead.
const effortOpen = ref(false);

function toggleEffort(): void {
    if (props.inline) {
        effortOpen.value = !effortOpen.value;
        return;
    }
    const touch = window.matchMedia("(hover: none)").matches;
    const narrow = window.matchMedia(`(max-width: ${BREAKPOINTS.l}px)`).matches;
    if (!touch && !narrow) return;
    effortOpen.value = !effortOpen.value;
}

// The details panel closes predictably: Escape (focus back on the trigger)
// and clicks outside it.
const picker = ref<HTMLDetailsElement | null>(null);

function closePicker(): void {
    if (picker.value) picker.value.open = false;
}

function onDocumentClick(event: MouseEvent): void {
    if (picker.value?.open && !picker.value.contains(event.target as Node)) closePicker();
}

function onDocumentKeydown(event: KeyboardEvent): void {
    if (event.key === "Escape" && picker.value?.open) {
        // Keep the settings modal open underneath the picker.
        event.stopPropagation();
        closePicker();
        picker.value.querySelector("summary")?.focus();
    }
}

onMounted(() => {
    document.addEventListener("click", onDocumentClick);
    document.addEventListener("keydown", onDocumentKeydown);
});
onUnmounted(() => {
    stopPolling();
    document.removeEventListener("click", onDocumentClick);
    document.removeEventListener("keydown", onDocumentKeydown);
});
</script>

<style lang="scss" scoped>
.picker {
    position: relative;

    .trigger {
        display: flex;
        align-items: baseline;
        gap: 0.45rem;
        list-style: none;
        cursor: pointer;
        padding: 0.4rem 0.6rem;
        border-radius: 0.55rem;
        max-width: 16rem;

        &::-webkit-details-marker {
            display: none;
        }

        &:hover {
            background: var(--hover, rgba(255, 255, 255, 0.06));
        }

        @media (pointer: coarse) {
            padding: 0.55rem 0.7rem;
        }

        .model {
            color: var(--text);
            font-size: 0.9rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }

        .effort {
            color: var(--muted);
            font-size: 0.9rem;
            text-transform: capitalize;
            flex-shrink: 0;
        }
    }

    .panel {
        position: absolute;
        bottom: calc(100% + 0.4rem);
        right: 0;
        z-index: 10;
        width: 21rem;
        max-width: calc(100vw - 2rem);
        padding: 0.4rem;
        border: 1px solid var(--border);
        border-radius: 0.9rem;
        background: var(--raised);
        box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);

        hr {
            border: none;
            border-top: 1px solid var(--border);
            margin: 0.35rem 0.55rem;
        }
    }

    // Only the model list scrolls; the panel itself must not clip the submenu.
    .list {
        max-height: min(20rem, 45vh);
        overflow-y: auto;
    }

    .group {
        display: flex;
        align-items: center;
        gap: 0.4rem;
        padding: 0.45rem 0.65rem 0.2rem;
        font-size: 0.75rem;
        color: var(--muted);

        // Green when the local server answers, red when it doesn't: a small
        // status chip so reachability never rides on the "Offline" text alone.
        .status {
            display: inline-flex;
            align-items: center;
            gap: 0.3rem;
            padding: 0.05rem 0.4rem;
            border: 1px solid var(--ok);
            border-radius: 999px;
            color: var(--ok);
            font-size: 0.7rem;
            font-weight: 600;

            .dot {
                width: 0.4rem;
                height: 0.4rem;
                border-radius: 50%;
                background: currentColor;
            }

            &.off {
                border-color: var(--danger);
                color: var(--danger);
            }
        }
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
        }

        .name {
            min-width: 0;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }

        .check {
            flex-shrink: 0;
            width: 1rem;
            height: 1rem;
            margin-left: auto;
            color: var(--accent);
        }

        .badge {
            flex-shrink: 0;
            padding: 0.1rem 0.45rem;
            border-radius: 999px;
            background: var(--hover, rgba(255, 255, 255, 0.06));
            color: var(--muted);
            font-size: 0.7rem;
        }
    }

    .effort-host {
        cursor: default;

        .value {
            display: flex;
            align-items: center;
            gap: 0.3rem;
            margin-left: auto;
            color: var(--muted);
            text-transform: capitalize;
        }

        .chev {
            width: 0.9rem;
            height: 0.9rem;
        }
    }

    .submenu {
        position: absolute;
        left: calc(100% + 0.4rem);
        bottom: -0.4rem;
        z-index: 11;
        flex-direction: column;
        width: 15rem;
        max-height: min(20rem, 50vh);
        overflow-y: auto;
        padding: 0.4rem;
        border: 1px solid var(--border);
        border-radius: 0.9rem;
        background: var(--raised);
        box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);
        visibility: hidden;
        opacity: 0;
        pointer-events: none;
        // Lingers briefly after hover-out, so crossing the gap does not close it.
        transition:
            opacity 0.12s ease,
            visibility 0s linear 0.15s;

        .item .name {
            text-transform: capitalize;
        }
    }

    // Tap (touch) or click (narrow windows) toggles the submenu; the `.open`
    // class drives it since those layouts have no hover to rely on.
    .effort-host.open .submenu {
        visibility: visible;
        opacity: 1;
        pointer-events: auto;
        transition: opacity 0.12s ease;
    }

    @media (hover: hover) {
        // The submenu opens on hover and stays for keyboard users while focus is inside.
        .effort-host:hover .submenu,
        .effort-host:focus-within .submenu {
            visibility: visible;
            opacity: 1;
            pointer-events: auto;
            transition: opacity 0.12s ease;
        }
    }

    // Invisible bridge over the gap, so the pointer can travel from row to submenu.
    .effort-host::after {
        content: "";
        position: absolute;
        top: -0.75rem;
        bottom: -0.75rem;
        right: -0.5rem;
        width: 0.5rem;
    }

    // Touch devices and narrow windows: a sideways flyout lands off-viewport there,
    // so the submenu becomes an inline accordion under the effort row instead.
    @media (hover: none), (max-width: variables.$l) {
        .effort-host {
            flex-wrap: wrap;
            cursor: pointer;
        }

        .effort-host .chev {
            transition: transform 0.12s ease;
        }

        .effort-host.open .chev {
            transform: rotate(90deg);
        }

        .effort-host::after {
            display: none;
        }

        .submenu {
            position: static;
            display: none;
            flex: 1 1 100%;
            width: auto;
            max-height: none;
            overflow: visible;
            margin: 0.35rem 0 0.1rem;
            padding: 0;
            border: none;
            border-top: 1px solid var(--border);
            border-radius: 0;
            background: none;
            box-shadow: none;
            visibility: visible;
            opacity: 1;
            pointer-events: auto;
            transition: none;
        }

        .effort-host.open .submenu {
            display: block;
        }
    }

    // Settings modal: the panel drops down under the trigger and the effort
    // pick expands inline, so nothing overflows the modal's clip.
    &.inline {
        .panel {
            top: calc(100% + 0.4rem);
            bottom: auto;
        }

        .effort-host {
            flex-wrap: wrap;
            cursor: pointer;

            &::after {
                display: none;
            }

            .chev {
                transition: transform 0.12s ease;
            }

            &.open .chev {
                transform: rotate(90deg);
            }
        }

        .submenu {
            position: static;
            display: none;
            flex: 1 1 100%;
            width: auto;
            max-height: none;
            overflow: visible;
            margin: 0.35rem 0 0.1rem;
            padding: 0;
            border: none;
            border-top: 1px solid var(--border);
            border-radius: 0;
            background: none;
            box-shadow: none;
            visibility: visible;
            opacity: 1;
            pointer-events: auto;
            transition: none;
        }

        .effort-host.open .submenu {
            display: block;
        }
    }
}
</style>
