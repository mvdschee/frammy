<template>
    <form class="composer" @submit.prevent="submit">
        <ul v-if="pendingAttachments.length" class="attachments">
            <li v-for="(pending, index) in pendingAttachments" :key="pending.url">
                <img :src="pending.url" alt="" />
                <button type="button" class="remove" :aria-label="t('chat.attachRemove')" @click="removePending(index)">
                    ✕
                </button>
            </li>
        </ul>
        <textarea
            ref="area"
            v-model="draft"
            :placeholder="t('chat.messagePlaceholder')"
            rows="1"
            :disabled="busy || locked"
            @input="resize"
            @keydown.enter.exact.prevent="submit"
        />
        <p v-if="attachmentError" class="attach-error" role="alert">{{ t(attachmentError) }}</p>
        <div class="row">
            <div class="slot">
                <slot name="left" />
                <button type="button" class="add" :aria-label="t('chat.attachImage')" @click="picker?.click()">
                    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
                        <path
                            d="M12 5v14M5 12h14"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linecap="round"
                        />
                    </svg>
                </button>
                <input ref="picker" type="file" accept="image/*" multiple hidden @change="onPicked" />
            </div>
            <div class="slot">
                <slot name="right" />
                <!-- While a reply streams, the send button becomes stop: it
                     halts generation server-side; partial output persists. -->
                <button v-if="busy" type="button" class="send stop" :aria-label="t('chat.stop')" @click="onStop">
                    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                        <rect x="6" y="6" width="12" height="12" rx="2" fill="currentColor" />
                    </svg>
                </button>
                <button
                    v-else-if="draft.trim() !== '' || pendingAttachments.length"
                    type="submit"
                    class="send"
                    :disabled="locked"
                >
                    ↑
                </button>
            </div>
        </div>
    </form>
</template>

<script lang="ts" setup>
import { nextTick, ref, watch } from "vue";
import { t } from "@/i18n";
import { useChat } from "@/features/chat/composables/useChat";

// `locked` blocks the composer without the busy state's stop button: the
// conversation is hard-capped and must be compacted before the next send.
const props = defineProps<{ busy: boolean; locked?: boolean }>();
const emit = defineEmits<{ send: [content: string] }>();

const { pendingAttachments, attachmentError, attach, removePending, stop } = useChat();

function onStop(): void {
    void stop();
}

const draft = ref("");
const area = ref<HTMLTextAreaElement | null>(null);
const picker = ref<HTMLInputElement | null>(null);

// The textarea grows with its content, up to a cap; past the cap it scrolls.
function resize(): void {
    const el = area.value;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
}

watch(draft, () => nextTick(resize));

function onPicked(): void {
    const files = Array.from(picker.value?.files ?? []);
    if (files.length) attach(files);
    if (picker.value) picker.value.value = "";
}

function submit(): void {
    const content = draft.value.trim();
    // An image-only message is valid: text may be empty while files wait.
    if ((!content && !pendingAttachments.value.length) || props.busy || props.locked) return;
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

    .attachments {
        display: flex;
        flex-wrap: wrap;
        gap: 0.4rem;
        margin: 0 0 0.5rem;
        padding: 0;
        list-style: none;

        li {
            position: relative;
            width: 4rem;
            height: 4rem;
        }

        img {
            width: 100%;
            height: 100%;
            object-fit: cover;
            border-radius: 0.6rem;
            display: block;
        }

        .remove {
            position: absolute;
            top: -0.35rem;
            right: -0.35rem;
            width: 1.25rem;
            height: 1.25rem;
            padding: 0;
            border: none;
            border-radius: 999px;
            background: var(--action, #383547);
            color: var(--text);
            font-size: 0.7rem;
            line-height: 1;
            cursor: pointer;
        }
    }

    .attach-error {
        color: var(--danger, #d16969);
        font-size: 0.8rem;
        margin: 0.35rem 0 0;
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

    .add {
        flex-shrink: 0;
        display: grid;
        place-items: center;
        width: 2.25rem;
        height: 2.25rem;
        padding: 0;
        border: none;
        border-radius: 50%;
        background: none;
        color: var(--muted);
        cursor: pointer;

        &:hover {
            color: var(--text);
            background: var(--action, #383547);
        }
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
