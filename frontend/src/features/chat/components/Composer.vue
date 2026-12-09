<template>
    <form class="composer" @submit.prevent="submit">
        <textarea
            ref="area"
            v-model="draft"
            :placeholder="t('chat.messagePlaceholder')"
            rows="1"
            :disabled="busy"
            @input="resize"
            @keydown.enter.exact.prevent="submit"
        />
        <div class="row">
            <div class="slot">
                <slot name="left" />
            </div>
            <div class="slot">
                <slot name="right" />
                <button v-if="draft.trim() !== '' || busy" type="submit" class="send" :disabled="busy">
                    {{ busy ? t("chat.sending") : "↑" }}
                </button>
            </div>
        </div>
    </form>
</template>

<script lang="ts" setup>
import { nextTick, ref, watch } from "vue";
import { t } from "@/i18n";

const props = defineProps<{ busy: boolean }>();
const emit = defineEmits<{ send: [content: string] }>();

const draft = ref("");
const area = ref<HTMLTextAreaElement | null>(null);

// The textarea grows with its content, up to a cap; past the cap it scrolls.
function resize(): void {
    const el = area.value;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
}

watch(draft, () => nextTick(resize));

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
    border-radius: 1.25rem;
    padding: 0.9rem 1rem 0.55rem;

    &:focus-within {
        border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
    }

    @media all and (max-width: variables.$m) {
        padding: 0.55rem;
    }

    textarea {
        display: block;
        width: 100%;
        max-height: 10rem;
        overflow-y: auto;
        resize: none;
        border: none;
        background: none;
        color: var(--text);
        font: inherit;
        line-height: 1.5;
        outline: none;

        &::placeholder {
            color: var(--muted);
        }

        &:disabled {
            opacity: 0.6;
        }
    }

    .row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.5rem;
        margin-top: 0.35rem;
        min-height: 2.25rem;
    }

    .slot {
        display: flex;
        align-items: center;
        gap: 0.25rem;
        min-width: 0;
    }

    .send {
        flex-shrink: 0;
        // Fits the "Sending…" label while busy, a circle at rest
        min-width: 2.25rem;
        height: 2.25rem;
        padding: 0 0.6rem;
        border: none;
        border-radius: 999px;
        background: var(--accent);
        color: var(--text);
        font-size: 1rem;
        cursor: pointer;

        &:active:not(:disabled) {
            background: color-mix(in oklab, var(--accent) 80%, black);
        }

        &:disabled {
            opacity: 0.4;
            cursor: default;
        }
    }
}
</style>
