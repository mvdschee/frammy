<template>
    <div class="chat-page">
        <Sidebar
            :conversations="conversations"
            :active-id="activeId"
            @select="select"
            @remove="remove"
            @rename="rename"
            @new="startNew"
        />

        <!-- Empty state: greeting + first message, no conversation yet -->
        <main v-if="!activeId" class="hero">
            <h1 class="greeting"><span class="glyph">⌾</span>{{ greeting }}</h1>
            <div class="composer-wrap">
                <Composer :busy="stream.active" @send="startConversation">
                    <template #left><ModelPicker /></template>
                </Composer>
            </div>
        </main>

        <!-- Active chat: top bar, messages, bottom composer -->
        <main v-else class="thread">
            <header class="topbar">
                <span class="title">{{ activeConversation?.title || activeConversation?.model }}</span>
                <span class="model">{{ activeConversation?.provider }} · {{ activeConversation?.model }}</span>
            </header>

            <div class="scroll">
                <div class="thread-inner">
                    <MessageList :messages="messages" />

                    <div v-if="stream.active" class="stream">
                        <ReasoningBlock v-if="stream.reasoning" :text="stream.reasoning" />
                        <ToolIndicator :running="stream.toolRunning" :calls="stream.toolCalls" />
                        <p v-if="stream.text" class="stream-text">{{ stream.text }}</p>
                    </div>

                    <p v-else-if="messages.length === 0" class="empty">{{ t("chat.emptyConversation") }}</p>
                </div>
            </div>

            <div class="composer-wrap">
                <p v-if="error" class="error">
                    {{ t(error) }}
                    <button @click="send(lastContent)">{{ t("chat.tryAgain") }}</button>
                </p>
                <Composer :busy="stream.active" @send="onSend" />
                <p class="disclaimer">{{ t("chat.disclaimer") }}</p>
            </div>
        </main>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from "vue";
import ModelPicker from "@/shared/config/ModelPicker.vue";
import { useSettings } from "@/shared/config/settings";
import Composer from "../components/Composer.vue";
import MessageList from "../components/MessageList.vue";
import ReasoningBlock from "../components/ReasoningBlock.vue";
import Sidebar from "../components/Sidebar.vue";
import ToolIndicator from "../components/ToolIndicator.vue";
import { useChat } from "../composables/useChat";
import { t } from "@/i18n";

const {
    conversations,
    activeId,
    activeConversation,
    messages,
    stream,
    error,
    loadConversations,
    select,
    create,
    remove,
    rename,
    send,
} = useChat();
const { provider, model, effort } = useSettings();

const lastContent = ref("");

const greeting = computed(() => {
    const hour = new Date().getHours();
    if (hour < 12) return t("chat.greetingMorning");
    if (hour < 18) return t("chat.greetingAfternoon");
    return t("chat.greetingEvening");
});

// First message typed into the hero composer: create the conversation with
// the shared settings, then send the message into it.
async function startConversation(content: string): Promise<void> {
    lastContent.value = content;
    await create(provider.value, model.value, effort.value);
    if (activeId.value) send(content);
}

function onSend(content: string): void {
    lastContent.value = content;
    send(content);
}

function startNew(): void {
    activeId.value = null;
}

onMounted(loadConversations);
</script>

<style lang="scss" scoped>
.chat-page {
    display: flex;
    height: 100vh;
}

.hero {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 0 1rem;
}

.greeting {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.2rem;
    margin-bottom: 1.6rem;

    .glyph {
        color: var(--accent);
        margin-right: 0.4rem;
    }
}

.thread {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
}

.topbar {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 0.9rem 1.4rem;
    border-bottom: 1px solid var(--border);

    .title {
        font-weight: 600;
    }

    .model {
        font-size: 0.8rem;
        color: var(--muted);
    }
}

.scroll {
    flex: 1;
    overflow-y: auto;
}

.thread-inner {
    max-width: 52rem;
    margin: 0 auto;
    padding: 1.6rem 1rem;
}

.stream {
    margin: 0.6rem 0;
}

.stream-text {
    margin: 0.2rem 0;
    white-space: pre-wrap;
}

.empty {
    color: var(--muted);
}

.composer-wrap {
    max-width: 52rem;
    width: 100%;
    margin: 0 auto;
    padding: 0 1rem 1rem;
}

.hero .composer-wrap {
    width: 36rem;
    max-width: 100%;
    padding: 0;
}

.disclaimer {
    text-align: center;
    font-size: 0.75rem;
    color: var(--muted);
    margin: 0.5rem 0 0;
}

.error {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0 0 0.4rem;

    button {
        border: none;
        background: none;
        color: var(--accent);
        cursor: pointer;
        font: inherit;
        text-decoration: underline;
    }
}
</style>
