<template>
    <aside class="sidebar">
        <div class="brand">{{ t("app.title") }}</div>

        <button class="new" @click="emit('new')">+ {{ t("chat.new") }}</button>

        <div class="section">
            <span>{{ t("chat.chats") }}</span>
        </div>

        <ul>
            <li v-for="c in conversations" :key="c.id" :class="{ active: c.id === activeId }">
                <!-- Rename mode: inline input replacing the title -->
                <form v-if="editing === c.id" class="edit" @submit.prevent="submitRename(c.id)">
                    <input
                        v-model="editValue"
                        :placeholder="c.title || c.model"
                        @keyup.escape="editing = null"
                        @blur="submitRename(c.id)"
                    />
                </form>
                <template v-else>
                    <button class="pick" @click="emit('select', c.id)">
                        <span class="title">{{ c.title || c.model }}</span>
                        <small>{{ c.model }}</small>
                    </button>
                    <div class="menu-wrap">
                        <button class="menu" :aria-label="t('chat.menu')" @click.stop="toggleMenu(c.id)">⋯</button>
                        <div v-if="menuOpen === c.id" class="popup" @click.stop>
                            <button
                                @click="
                                    startRename(c.id);
                                    menuOpen = null;
                                "
                            >
                                ✏️ {{ t("chat.rename") }}
                            </button>
                            <button
                                class="danger"
                                @click="
                                    emit('remove', c.id);
                                    menuOpen = null;
                                "
                            >
                                🗑️ {{ t("chat.remove") }}
                            </button>
                        </div>
                    </div>
                </template>
            </li>
        </ul>
        <div class="spacer"></div>
        <button class="settings" @click="router.push('/settings')">{{ t("page.settings") }}</button>
    </aside>
</template>

<script lang="ts" setup>
import { onMounted, onUnmounted, ref } from "vue";
import { useRouter } from "vue-router";
import type { Conversation } from "../api/chat";
import { t } from "@/i18n";

const router = useRouter();

const props = defineProps<{
    conversations: Conversation[];
    activeId: string | null;
}>();

const emit = defineEmits<{
    select: [id: string];
    remove: [id: string];
    rename: [id: string, title: string];
    new: [];
}>();

// Per-item "⋯" menu and inline rename state
const menuOpen = ref<string | null>(null);
const editing = ref<string | null>(null);
const editValue = ref("");

function toggleMenu(id: string): void {
    menuOpen.value = menuOpen.value === id ? null : id;
}

function startRename(id: string): void {
    const conversation = props.conversations.find((c) => c.id === id);
    editValue.value = conversation?.title ?? "";
    editing.value = id;
}

function submitRename(id: string): void {
    if (editing.value !== id) return;
    editing.value = null;
    const title = editValue.value.trim();
    if (title) emit("rename", id, title);
}

function closeMenus(event: MouseEvent): void {
    if (!(event.target as HTMLElement).closest(".menu-wrap")) menuOpen.value = null;
}

onMounted(() => document.addEventListener("click", closeMenus));
onUnmounted(() => document.removeEventListener("click", closeMenus));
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

        .menu-wrap {
            position: relative;
            display: flex;
            align-items: center;

            .menu {
                border: none;
                background: none;
                color: var(--muted);
                cursor: pointer;
                padding: 0 0.5rem;
                font: inherit;

                &:hover {
                    color: var(--text);
                }
            }

            .popup {
                position: absolute;
                top: 100%;
                right: 0;
                z-index: 10;
                min-width: 8rem;
                background: var(--raised);
                border: 1px solid var(--border);
                border-radius: 0.5rem;
                box-shadow: 0 4px 12px rgb(0 0 0 / 0.25);
                overflow: hidden;

                button {
                    display: block;
                    width: 100%;
                    text-align: left;
                    padding: 0.4rem 0.7rem;
                    border: none;
                    background: none;
                    color: var(--text);
                    cursor: pointer;
                    font: inherit;

                    &:hover {
                        background: var(--hover);
                    }

                    &.danger:hover {
                        color: var(--danger);
                    }
                }
            }
        }

        .edit {
            flex: 1;

            input {
                width: 100%;
                box-sizing: border-box;
                padding: 0.45rem 0.6rem;
                border: 1px solid var(--accent);
                border-radius: 0.5rem;
                background: var(--raised);
                color: var(--text);
                font: inherit;
                outline: none;
            }
        }
    }
}
</style>
