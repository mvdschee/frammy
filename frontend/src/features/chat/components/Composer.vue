<template>
    <form class="composer" @submit.prevent="submit">
        <textarea
            v-model="draft"
            :placeholder="t('chat.messagePlaceholder')"
            rows="2"
            :disabled="busy"
            @keydown.enter.exact.prevent="submit"
        />
        <div class="row">
            <slot name="left" />
            <button type="submit" class="send" :disabled="busy || draft.trim() === ''">
                {{ busy ? t("chat.sending") : "↑" }}
            </button>
        </div>
    </form>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { t } from "@/i18n";

const props = defineProps<{ busy: boolean }>();
const emit = defineEmits<{ send: [content: string] }>();

const draft = ref("");

function submit(): void {
    const content = draft.value.trim();
    if (!content || props.busy) return;
    emit("send", content);
    draft.value = "";
}
</script>

<style lang="scss" scoped>
.composer {
    background: var(--raised);
    border: 1px solid var(--border);
    border-radius: 1rem;
    padding: 0.7rem 0.8rem 0.5rem;

    textarea {
        width: 100%;
        resize: none;
        border: none;
        background: none;
        color: var(--text);
        font: inherit;
        outline: none;
    }

    .row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.5rem;
    }

    .send {
        width: 2rem;
        height: 2rem;
        border: none;
        border-radius: 0.5rem;
        background: var(--accent);
        color: var(--bg);
        font-size: 1rem;
        cursor: pointer;

        &:disabled {
            opacity: 0.4;
            cursor: default;
        }
    }
}
</style>
