<template>
    <button v-if="url" type="button" class="attachment" :aria-label="t('chat.viewImage')" @click="show">
        <img :src="url" alt="" loading="lazy" />
    </button>
    <button v-else-if="failed" type="button" class="attachment retry" @click="load">
        {{ t("chat.attachmentRetry") }}
    </button>
</template>

<script lang="ts" setup>
import { onMounted, ref } from "vue";
import { attachmentUrl } from "../lib/attachments";
import { openLightbox } from "../lib/lightbox";
import { t } from "@/i18n";

const props = defineProps<{ id: string }>();

const url = ref<string | null>(null);
const failed = ref(false);

onMounted(load);

async function load(): Promise<void> {
    failed.value = false;
    try {
        url.value = await attachmentUrl(props.id);
    } catch {
        // a missing/broken image renders a retry chip; the text stays readable
        failed.value = true;
    }
}

function show(): void {
    if (url.value) void openLightbox(url.value, props.id);
}
</script>

<style lang="scss" scoped>
.attachment {
    display: block;
    padding: 0;
    border: none;
    background: none;
    cursor: zoom-in;

    img {
        max-width: 14rem;
        max-height: 14rem;
        object-fit: cover;
        border-radius: 0.6rem;
        display: block;
    }
}

.retry {
    padding: 0.4rem 0.75rem;
    border-radius: 0.6rem;
    font-size: 0.85rem;
}
</style>
