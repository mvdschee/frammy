<template>
    <div
        class="layout"
        :class="{ 'sidebar-hidden': sidebarHidden }"
        :style="{ height: `calc(var(--app-height, 100dvh) - ${kbInset}px)` }"
    >
        <button ref="menuToggle" class="menu-toggle" :aria-label="t('app.menu')" @click="sidebarOpen = true">
            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                <path d="M3 6h18M3 12h18M3 18h18" />
            </svg>
        </button>
        <button
            v-if="revealable"
            ref="revealToggle"
            class="sidebar-reveal"
            :aria-label="t('sidebar.expand')"
            @click="sidebarOpen = true"
        >
            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                <rect x="3" y="4" width="18" height="16" rx="3" />
                <path d="M9 4v16" />
            </svg>
        </button>
        <div v-if="sidebarOpen" class="scrim" :class="{ overlay: sidebarHidden }" @click="sidebarOpen = false"></div>
        <Sidebar
            :open="sidebarOpen"
            :hidden="sidebarHidden"
            @open-settings="openSettings()"
            @close="closeDrawer"
            @navigate="sidebarOpen = false"
            @toggle-hidden="toggleHidden"
        />
        <SettingsModal v-model:open="settingsOpen" />
        <router-view />
        <ToastHost />
    </div>
</template>

<script lang="ts" setup>
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { t } from "@/i18n";
import SettingsModal from "@/features/settings/components/SettingsModal.vue";
import ToastHost from "@/shared/components/ToastHost.vue";
import { useSettingsModal } from "@/shared/composables/useSettingsModal";
import Sidebar from "./Sidebar.vue";

// Shell shared by all internal pages: sidebar + settings modal around the
// routed page. Auth/setup/welcome pages render without this shell. On narrow
// screens the sidebar becomes an off-canvas drawer behind the toggle. The
// sidebar can also be collapsed away on desktop: a hover-revealed button in
// its place opens it as an overlay, mirroring the mobile drawer.
const sidebarOpen = ref(false);
const { open: settingsOpen, openSettings } = useSettingsModal();
const menuToggle = ref<HTMLButtonElement | null>(null);
const revealToggle = ref<HTMLButtonElement | null>(null);

// Per-device pick, so localStorage is deliberate here: unlike language it is
// not an account setting.
const HIDDEN_KEY = "frammy.sidebar.hidden";
const sidebarHidden = ref(localStorage.getItem(HIDDEN_KEY) === "1");

const revealable = computed(() => sidebarHidden.value && !sidebarOpen.value);

function toggleHidden(): void {
    sidebarHidden.value = !sidebarHidden.value;
    localStorage.setItem(HIDDEN_KEY, sidebarHidden.value ? "1" : "0");
    sidebarOpen.value = false;
}

// Escape close: keyboard focus goes back to the trigger, not nowhere
function closeDrawer(): void {
    sidebarOpen.value = false;
    void nextTick(() => (sidebarHidden.value ? revealToggle : menuToggle).value?.focus());
}

// iOS keeps the 100dvh shell full height when the keyboard opens and only
// scrolls the visual viewport, leaving the composer behind the keyboard.
// Shrinking the shell by the covered amount pins it right above the keyboard.
const kbInset = ref(0);

function onVisualViewport(): void {
    const vv = window.visualViewport;
    const el = document.activeElement;
    const typing = el instanceof HTMLElement && (el.tagName === "TEXTAREA" || el.tagName === "INPUT");
    const hidden = vv ? window.innerHeight - Math.round(vv.offsetTop + vv.height) : 0;
    kbInset.value = typing && hidden > 120 ? hidden : 0;
}

onMounted(() => {
    window.visualViewport?.addEventListener("resize", onVisualViewport);
    window.visualViewport?.addEventListener("scroll", onVisualViewport);
});

onUnmounted(() => {
    window.visualViewport?.removeEventListener("resize", onVisualViewport);
    window.visualViewport?.removeEventListener("scroll", onVisualViewport);
});
</script>

<style lang="scss" scoped>
.layout {
    display: flex;
    height: var(--app-height, 100dvh);
}

.icon {
    width: 1.25rem;
    height: 1.25rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
}

.menu-toggle {
    position: fixed;
    // Centered in the 4.25rem mobile header band, with 0.75rem clearance on
    // every side so the title row and action buttons line up with it.
    top: calc(0.75rem + env(safe-area-inset-top, 0px));
    left: max(0.75rem, env(safe-area-inset-left, 0px));
    z-index: 50;
    display: none;
    place-items: center;
    width: 2.75rem;
    height: 2.75rem;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.6rem;
    background: var(--raised);
    color: var(--text);
    cursor: pointer;
    box-shadow: 0 2px 8px rgb(0 0 0 / 0.2);
}

// Floating button in place of the collapsed-away sidebar, always visible so
// the way back is discoverable; same look as the mobile menu toggle
.sidebar-reveal {
    position: fixed;
    // Matches the hidden-sidebar topbar's padding so the button is centered
    // vertically in the header.
    top: calc(1rem + env(safe-area-inset-top, 0px));
    left: max(1.25rem, env(safe-area-inset-left, 0px));
    z-index: 50;
    display: none;
    place-items: center;
    width: 2.75rem;
    height: 2.75rem;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.6rem;
    background: var(--raised);
    color: var(--text);
    cursor: pointer;
    box-shadow: 0 2px 8px rgb(0 0 0 / 0.2);

    &:hover {
        background: color-mix(in oklab, var(--raised) 88%, var(--text));
    }
}

@media all and (min-width: variables.$m + 0.02px) {
    .sidebar-reveal {
        display: grid;
    }
}

.scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgb(0 0 0 / 0.45);
}

@media all and (max-width: variables.$m) {
    .menu-toggle {
        display: grid;
    }
}

// Just above the mobile boundary, so exactly $m still counts as mobile.
// The overlay scrim also applies on desktop when the sidebar was collapsed
// away and is temporarily opened.
@media all and (min-width: variables.$m + 0.02px) {
    .scrim:not(.overlay) {
        display: none;
    }
}
</style>
