<template>
    <aside class="sidebar">
        <div class="brand">{{ t("app.title") }}</div>

        <button class="new" @click="emit('new')">+ {{ t("chat.new") }}</button>

        <div class="section">
            <span>{{ t("chat.chats") }}</span>
        </div>

        <ul>
            <li v-for="c in conversations" :key="c.id" :class="{ active: c.id === activeId }">
                <button class="pick" @click="emit('select', c.id)">
                    <span class="title">{{ c.title || c.model }}</span>
                    <small>{{ c.model }}</small>
                </button>
                <button class="del" :title="c.id" @click="emit('remove', c.id)">×</button>
            </li>
        </ul>
        <div class="spacer"></div>
        <button class="settings" @click="router.push('/settings')">{{ t("page.settings") }}</button>
    </aside>
</template>

<script lang="ts" setup>
import { useRouter } from "vue-router";
import type { Conversation } from "../api/chat";
import { t } from "@/i18n";

const router = useRouter();

defineProps<{
    conversations: Conversation[];
    activeId: string | null;
}>();

const emit = defineEmits<{
    select: [id: string];
    remove: [id: string];
    new: [];
}>();
</script>

<style lang="scss" scoped>
.sidebar {
    display: flex;
    flex-direction: column;
    width: 16rem;
    flex-shrink: 0;
    background: var(--sidebar);
    padding: 0.8rem;
}

.brand {
    font-family: var(--display);
    font-size: 1.2rem;
    padding: 0.3rem 0.5rem 1rem;
}

.spacer {
    flex: 1;
}

.settings {
    text-align: left;
    padding: 0.5rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }
}

.new {
    text-align: left;
    padding: 0.5rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: var(--raised);
    color: var(--text);
    font: inherit;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }
}

.section {
    padding: 1rem 0.5rem 0.4rem;
    font-size: 0.75rem;
    color: var(--muted);
}

ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;

    li {
        display: flex;
        align-items: stretch;
        border-radius: 0.5rem;

        &:hover {
            background: var(--hover);
        }

        &.active {
            background: var(--raised);
        }

        .pick {
            flex: 1;
            min-width: 0;
            text-align: left;
            padding: 0.45rem 0.6rem;
            border: none;
            background: none;
            color: var(--text);
            cursor: pointer;
            font: inherit;

            .title {
                display: block;
                overflow: hidden;
                text-overflow: ellipsis;
                white-space: nowrap;
            }

            small {
                display: block;
                color: var(--muted);
                overflow: hidden;
                text-overflow: ellipsis;
                white-space: nowrap;
            }
        }

        .del {
            border: none;
            background: none;
            color: var(--muted);
            cursor: pointer;
            padding: 0 0.5rem;

            &:hover {
                color: var(--danger);
            }
        }
    }
}
</style>
