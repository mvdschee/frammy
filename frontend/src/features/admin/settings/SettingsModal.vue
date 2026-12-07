<template>
    <Teleport to="body">
        <div v-if="open" class="overlay" @click.self="close">
            <div class="panel" role="dialog" :aria-label="t('page.settings')">
                <header class="head">
                    <h2 class="title">{{ t("page.settings") }}</h2>
                    <button class="close" :aria-label="t('page.close')" @click="close">✕</button>
                </header>

                <div class="body">
                    <nav class="nav">
                        <button class="item" :class="{ active: active === 'account' }" @click="active = 'account'">
                            {{ t("settings.account") }}
                        </button>
                        <button class="item" :class="{ active: active === 'keys' }" @click="active = 'keys'">
                            {{ t("settings.apiKeys") }}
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
                        <AccountSection v-if="active === 'account'" />
                        <ApiKeysSection v-else-if="active === 'keys'" />
                        <AdminSection v-else-if="isAdmin" />
                    </div>
                </div>
            </div>
        </div>
    </Teleport>
</template>

<script lang="ts" setup>
import { onUnmounted, ref } from "vue";
import { t } from "@/i18n";
import { useAuth } from "@/features/auth/composables/useAuth";
import AccountSection from "@/features/admin/settings/sections/AccountSection.vue";
import ApiKeysSection from "@/features/admin/settings/sections/ApiKeysSection.vue";
import AdminSection from "@/features/admin/settings/sections/AdminSection.vue";

// Large settings surface with a left nav of sections, Claude-style. Sections
// mount on selection (fresh data each time); the admin tab is role-gated.
const open = defineModel<boolean>("open", { default: false });

type Section = "account" | "keys" | "admin";
const active = ref<Section>("account");
const { isAdmin } = useAuth();

function onKeydown(event: KeyboardEvent): void {
    if (event.key === "Escape") close();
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
    width: 56rem;
    max-width: 100%;
    height: 85vh;
    max-height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 12px 40px rgb(0 0 0 / 0.4);
    overflow: hidden;
}

.head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 1.1rem 1.4rem 0.9rem;

    .title {
        font-family: var(--display);
        font-weight: 400;
        font-size: 1.6rem;
        margin: 0;
    }

    .close {
        border: none;
        background: none;
        color: var(--muted);
        font: inherit;
        cursor: pointer;

        &:hover {
            color: var(--text);
        }
    }
}

.body {
    flex: 1;
    min-height: 0;
    display: flex;
    border-top: 1px solid var(--border);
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
        padding: 0.55rem 0.7rem;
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
    padding: 1.2rem 1.4rem;
}
</style>
