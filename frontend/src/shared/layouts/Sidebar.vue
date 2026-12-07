<template>
    <aside class="sidebar">
        <div class="brand">{{ t("app.title") }}</div>

        <button class="new" @click="newChat()">+ {{ t("chat.new") }}</button>

        <button class="header" @click="collapsed = !collapsed">
            <span>{{ t("chat.chatsAndTasks") }}</span>
            <span class="chevron" :class="{ collapsed }">▾</span>
        </button>

        <ul v-show="!collapsed">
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
                    <button class="pick" @click="select(c.id)">
                        <span class="dot"></span>
                        <span class="title">{{ c.title || c.model }}</span>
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
                                    remove(c.id);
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
        <button class="settings" @click="emit('open-settings')">
            <span class="gear">⚙</span>{{ t("page.settings") }}
        </button>
    </aside>
</template>

<script lang="ts" setup>
import { onMounted, onUnmounted, ref } from "vue";
import { useChat } from "@/features/chat/composables/useChat";
import { t } from "@/i18n";

const emit = defineEmits<{
    "open-settings": [];
}>();

// Reads the shared chat state directly: sidebar and chat page work on the
// same conversations.
const { conversations, activeId, select, remove, rename, newChat } = useChat();

// Chat list collapse (header chevron), per-item "⋯" menu and inline rename state
const collapsed = ref(false);
const menuOpen = ref<string | null>(null);
const editing = ref<string | null>(null);
const editValue = ref("");

function toggleMenu(id: string): void {
    menuOpen.value = menuOpen.value === id ? null : id;
}

function startRename(id: string): void {
    const conversation = conversations.value.find((c) => c.id === id);
    editValue.value = conversation?.title ?? "";
    editing.value = id;
}

function submitRename(id: string): void {
    if (editing.value !== id) return;
    editing.value = null;
    const title = editValue.value.trim();
    if (title) rename(id, title);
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
    width: 17rem;
    flex-shrink: 0;
    background: var(--sidebar);
    padding: 0.8rem;
}

.brand {
    font-family: var(--display);
    font-size: 1.2rem;
    padding: 0 0 1rem 2rem;
}

.header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    text-align: left;
    padding: 0.4rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    cursor: pointer;

    &:hover {
        background: var(--hover);
    }

    .chevron {
        color: var(--muted);
        font-size: 0.8rem;
        transition: transform 0.15s;

        &.collapsed {
            transform: rotate(-90deg);
        }
    }
}

.settings {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    text-align: left;
    padding: 0.55rem 0.6rem;
    border: none;
    border-radius: 0.5rem;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;

    .gear {
        font-size: 1rem;
    }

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

ul {
    list-style: none;
    height: 100%;
    margin: 0.4rem 0 0;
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
            display: flex;
            align-items: center;
            gap: 0.5rem;
            text-align: left;
            padding: 0.45rem 0.6rem;
            border: none;
            background: none;
            color: var(--text);
            cursor: pointer;
            font: inherit;

            .dot {
                flex-shrink: 0;
                width: 0.45rem;
                height: 0.45rem;
                border: 1px solid var(--muted);
                border-radius: 50%;
            }

            .title {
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
