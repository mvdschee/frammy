<template>
    <div class="account">
        <h3 class="block-title">{{ t("settings.account") }}</h3>
        <dl class="rows" v-if="me">
            <div class="row">
                <dt>{{ t("settings.name") }}</dt>
                <dd>{{ me.name }}</dd>
            </div>
            <div class="row">
                <dt>{{ t("settings.email") }}</dt>
                <dd>{{ me.email }}</dd>
            </div>
            <div class="row">
                <dt>{{ t("settings.role") }}</dt>
                <dd>{{ me.role === "admin" ? t("settings.roleAdmin") : t("settings.roleMember") }}</dd>
            </div>
        </dl>
    </div>
</template>

<script lang="ts" setup>
import { t } from "@/i18n";
import { useAuth } from "@/features/auth/composables/useAuth";

// Read-only account info from the session (/auth/me).
const { me } = useAuth();
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.rows {
    margin: 0;
    display: flex;
    flex-direction: column;

    .row {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
        gap: 1rem;
        padding: 0.7rem 0;
        border-bottom: 1px solid var(--border);

        &:last-child {
            border-bottom: none;
        }

        dt {
            color: var(--muted);
            font-size: 0.85rem;
        }

        dd {
            margin: 0;
            font-size: 0.9rem;
            text-align: right;
            overflow-wrap: anywhere;
        }
    }
}
</style>
