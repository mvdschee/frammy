<template>
    <Teleport to="body">
        <Transition name="modal">
            <div v-if="open" class="overlay" @click.self="close">
                <div class="panel" role="dialog" aria-modal="true" tabindex="-1" :aria-label="t('page.settings')">
                    <!-- Full-panel takeover layer: a section can teleport a
                         deeper view here (the memory browser), covering nav
                         and header. Empty means hidden. Rendered first so
                         teleports from the sections below always find it. -->
                    <div id="settings-layer" class="layer"></div>

                    <header class="head">
                        <h2 class="title">{{ t("page.settings") }}</h2>
                        <button class="close" :aria-label="t('page.close')" @click="close">
                            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M18 6L6 18M6 6l12 12" />
                            </svg>
                        </button>
                    </header>

                    <div class="body">
                        <nav class="nav" :aria-label="t('page.settings')">
                            <button class="item" :class="{ active: active === 'general' }" @click="active = 'general'">
                                {{ t("settings.general") }}
                            </button>
                            <button class="item" :class="{ active: active === 'account' }" @click="active = 'account'">
                                {{ t("settings.account") }}
                            </button>
                            <button class="item" :class="{ active: active === 'tasks' }" @click="active = 'tasks'">
                                {{ t("settings.taskTitle") }}
                            </button>
                            <button
                                class="item"
                                :class="{ active: active === 'instruction' }"
                                @click="active = 'instruction'"
                            >
                                {{ t("settings.personalisation") }}
                            </button>
                            <button class="item" :class="{ active: active === 'trash' }" @click="active = 'trash'">
                                {{ t("settings.trashTitle") }}
                            </button>
                            <button class="item" :class="{ active: active === 'keys' }" @click="active = 'keys'">
                                {{ t("settings.apiKeys") }}
                            </button>
                            <button class="item" :class="{ active: active === 'usage' }" @click="active = 'usage'">
                                {{ t("settings.usage") }}
                            </button>
                            <!-- Admin sections only make sense for the admin role. -->
                            <button
                                v-if="isAdmin"
                                class="item"
                                :class="{ active: active === 'admin' }"
                                @click="active = 'admin'"
                            >
                                {{ t("settings.admin") }}
                            </button>
                        </nav>

                        <div class="content">
                            <GeneralSection v-if="active === 'general'" />
                            <AccountSection v-else-if="active === 'account'" />
                            <template v-else-if="active === 'tasks'">
                                <TaskSection />
                                <CompactionSection class="compaction" />
                            </template>
                            <PersonalisationSection v-else-if="active === 'instruction'" />
                            <TrashedSection v-else-if="active === 'trash'" />
                            <ApiKeysSection v-else-if="active === 'keys'" />
                            <UsageSection v-else-if="active === 'usage'" />
                            <AdminSection v-else-if="isAdmin" />
                        </div>
                    </div>
                </div>
            </div>
        </Transition>
    </Teleport>
</template>

<script lang="ts" setup>
import { nextTick, onUnmounted, ref, watch } from "vue";
import { t } from "@/i18n";
import { useAuth } from "@/features/auth/composables/useAuth";
import GeneralSection from "@/features/settings/components/sections/GeneralSection.vue";
import AccountSection from "@/features/settings/components/sections/AccountSection.vue";
import TaskSection from "@/features/settings/components/sections/TaskSection.vue";
import CompactionSection from "@/features/settings/components/sections/CompactionSection.vue";
import ApiKeysSection from "@/features/settings/components/sections/ApiKeysSection.vue";
import AdminSection from "@/features/admin/components/AdminSection.vue";
import PersonalisationSection from "@/features/personality/components/PersonalisationSection.vue";
import TrashedSection from "@/features/settings/components/sections/TrashedSection.vue";
import UsageSection from "@/features/usage/components/UsageSection.vue";
import { useSettingsModal, type SettingsSection } from "@/shared/composables/useSettingsModal";

// Large settings surface with a left nav of sections. Sections
// mount on selection (fresh data each time); the admin tab is role-gated.
// The dialog traps keyboard focus and restores it to the trigger on close.
const open = defineModel<boolean>("open", { default: false });

type Section = SettingsSection;
const active = ref<Section>("general");
const { section: requestedSection } = useSettingsModal();
const { isAdmin } = useAuth();

const panel = ref<HTMLElement | null>(null);
let lastActive: HTMLElement | null = null;

watch(open, (isOpen) => {
    if (isOpen) {
        active.value = requestedSection.value;
        lastActive = document.activeElement as HTMLElement | null;
        document.body.style.overflow = "hidden";
        nextTick(() => panel.value?.focus());
    } else {
        document.body.style.overflow = "";
        lastActive?.focus();
        lastActive = null;
    }
});

onUnmounted(() => {
    document.body.style.overflow = "";
});

function onKeydown(event: KeyboardEvent): void {
    if (!open.value || !panel.value) return;
    if (event.key === "Escape") {
        close();
        return;
    }
    // Tab cycles inside the dialog instead of reaching the page behind it
    if (event.key !== "Tab") return;
    const focusables = Array.from(
        panel.value.querySelectorAll<HTMLElement>(
            'button, input, select, textarea, a[href], summary, [tabindex]:not([tabindex="-1"])',
        ),
    ).filter((el) => !el.hasAttribute("disabled") && el.getClientRects().length > 0);
    if (focusables.length === 0) {
        event.preventDefault();
        return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const current = document.activeElement;
    if (event.shiftKey && (current === first || current === panel.value)) {
        event.preventDefault();
        last.focus();
    } else if (!event.shiftKey && current === last) {
        event.preventDefault();
        first.focus();
    }
}

window.addEventListener("keydown", onKeydown);
onUnmounted(() => window.removeEventListener("keydown", onKeydown));

function close(): void {
    open.value = false;
}
</script>

<style lang="scss" scoped>
.overlay {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgb(0 0 0 / 0.5);
    padding: 1rem;
}

.panel {
    position: relative;
    width: 64rem;
    max-width: 100%;
    height: 85vh;
    max-height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 8px 32px rgb(0 0 0 / 0.35);
    overflow: hidden;

    &:focus {
        outline: none;
    }
}

.head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 1.1rem 1.4rem 0.9rem;

    .title {
        font-family: var(--display);
        font-weight: 400;
        font-size: 1.6rem;
        margin: 0;
    }

    .close {
        display: grid;
        place-items: center;
        width: 2.75rem;
        height: 2.75rem;
        flex-shrink: 0;
        border: none;
        border-radius: 0.5rem;
        background: none;
        color: var(--muted);
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }
    }
}

.icon {
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
}

.body {
    flex: 1;
    min-height: 0;
    display: flex;
    border-top: 1px solid var(--border);
}

.layer {
    position: absolute;
    inset: 0;
    z-index: 2;
    background: var(--raised);
    overflow-y: auto;
    overscroll-behavior: contain;

    &:empty {
        display: none;
    }
}

.nav {
    width: 14rem;
    flex-shrink: 0;
    padding: 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    border-right: 1px solid var(--border);

    .item {
        text-align: left;
        border: none;
        background: none;
        color: var(--muted);
        font: inherit;
        font-size: 0.9rem;
        padding: 0.6rem 0.7rem;
        border-radius: 0.4rem;
        cursor: pointer;

        &:hover {
            background: var(--hover);
            color: var(--text);
        }

        &.active {
            background: var(--hover);
            color: var(--text);
            font-weight: 600;
        }
    }
}

.content {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 1.2rem 1.4rem;

    .compaction {
        margin-top: 1.6rem;
    }
}

// Entrance: short functional fade, panel rises a few pixels
.modal-enter-active,
.modal-leave-active {
    transition: opacity 0.14s ease;
}

.modal-enter-from,
.modal-leave-to {
    opacity: 0;
}

.modal-enter-active .panel {
    transition: transform 0.14s ease;
}

.modal-enter-from .panel {
    transform: translateY(6px) scale(0.98);
}

// Narrow screens: full-height sheet, nav becomes a horizontal tab row at the
// bottom edge (like a tab bar), clear of the home indicator.
@media all and (max-width: variables.$s) {
    .overlay {
        padding: 0;
    }

    .panel {
        width: 100%;
        height: 100%;
        max-height: 100%;
        border: none;
        border-radius: 0;
    }

    .head {
        padding-top: calc(1.1rem + env(safe-area-inset-top, 0px));
    }

    .body {
        flex-direction: column;
    }

    .content {
        order: 1;
        padding-bottom: 1.2rem;
    }

    .nav {
        order: 2;
        width: auto;
        flex-direction: row;
        overflow-x: auto;
        padding: 0.4rem 0.8rem;
        padding-bottom: calc(0.4rem + env(safe-area-inset-bottom, 0px));
        border-right: none;
        border-top: 1px solid var(--border);

        .item {
            flex-shrink: 0;
        }
    }
}

@media (prefers-reduced-motion: reduce) {
    .modal-enter-active,
    .modal-leave-active,
    .modal-enter-active .panel {
        transition: none;
    }
}
</style>
