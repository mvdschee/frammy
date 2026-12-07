<template>
    <div class="layout">
        <button ref="menuToggle" class="menu-toggle" :aria-label="t('app.menu')" @click="sidebarOpen = true">
            <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                <path d="M3 6h18M3 12h18M3 18h18" />
            </svg>
        </button>
        <div v-if="sidebarOpen" class="scrim" @click="sidebarOpen = false"></div>
        <Sidebar
            :open="sidebarOpen"
            @open-settings="settingsOpen = true"
            @close="closeDrawer"
            @navigate="sidebarOpen = false"
        />
        <SettingsModal v-model:open="settingsOpen" />
        <router-view />
    </div>
</template>

<script lang="ts" setup>
import { nextTick, ref } from "vue";
import { t } from "@/i18n";
import SettingsModal from "@/features/admin/settings/SettingsModal.vue";
import Sidebar from "./Sidebar.vue";

// Shell shared by all internal pages: sidebar + settings modal around the
// routed page. Auth/setup/welcome pages render without this shell. On narrow
// screens the sidebar becomes an off-canvas drawer behind the toggle.
const sidebarOpen = ref(false);
const settingsOpen = ref(false);
const menuToggle = ref<HTMLButtonElement | null>(null);

// Escape close: keyboard focus goes back to the trigger, not nowhere
function closeDrawer(): void {
    sidebarOpen.value = false;
    void nextTick(() => menuToggle.value?.focus());
}
</script>

<style lang="scss" scoped>
.layout {
    display: flex;
    height: 100vh;
    height: 100dvh;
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
    top: max(0.75rem, env(safe-area-inset-top, 0px));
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

.scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgb(0 0 0 / 0.45);
}

@media (max-width: 760px) {
    .menu-toggle {
        display: grid;
    }
}

@media (min-width: 761px) {
    .scrim {
        display: none;
    }
}
</style>
