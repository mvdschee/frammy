<template>
    <!-- Open while streaming so the reasoning types out visibly; a manual
         toggle wins once the reply settles (the binding stops then). -->
    <details v-if="text" class="reasoning" :open="live || undefined" @toggle="measure">
        <summary>{{ t("chat.thinking") }}</summary>
        <p ref="textEl" class="reasoning-text" :class="{ capped: live, tailing }">{{ text }}</p>
    </details>
</template>

<script lang="ts" setup>
import { nextTick, ref, watch } from "vue";
import { t } from "@/i18n";

const props = defineProps<{ text: string; live?: boolean }>();

const textEl = ref<HTMLElement | null>(null);
const tailing = ref(false);

// The fade only applies while streaming, and only once the text actually
// overflows the line cap; short reasoning renders without one. Re-measured on
// text growth and on toggling (a collapsed details hides its content, so it
// measures as 0).
async function measure(): Promise<void> {
    await nextTick();
    const el = textEl.value;
    tailing.value = !!props.live && !!el && el.scrollHeight > el.clientHeight + 1;
}

watch(() => [props.text, props.live], measure, { immediate: true });
</script>

<style lang="scss" scoped>
.reasoning {
    margin: 0 0 0.4rem;
    font-size: 0.85rem;

    summary {
        cursor: pointer;
        color: var(--muted);
    }
}

.reasoning-text {
    margin: 0.3rem 0 0;
    color: var(--muted);
    white-space: pre-wrap;
    line-height: 1.5;

    // While streaming, cap at three lines and keep the newest text visible:
    // the text is pinned to the bottom and older text disappears through a
    // fade at the top.
    &.capped {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        max-height: 4.5em;
        overflow: hidden;

        &.tailing {
            -webkit-mask-image: linear-gradient(to bottom, transparent, black 2.2em);
            mask-image: linear-gradient(to bottom, transparent, black 2.2em);
        }
    }
}
</style>
