<template>
    <div class="layout">
        <Sidebar @open-settings="settingsOpen = true" />
        <SettingsModal v-model:open="settingsOpen" />
        <router-view />
    </div>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import SettingsModal from "@/features/admin/settings/SettingsModal.vue";
import Sidebar from "./Sidebar.vue";

// Shell shared by all internal pages: sidebar + settings modal around the
// routed page. Auth/setup/welcome pages render without this shell.
const settingsOpen = ref(false);
</script>

<style lang="scss" scoped>
.layout {
    display: flex;
    height: 100vh;
}
</style>
