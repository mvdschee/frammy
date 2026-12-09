<template>
    <Teleport to="body">
        <div v-if="image" class="lightbox" @click="closeLightbox">
            <a class="download" :href="image.url" :download="image.filename" @click.stop>
                {{ t("chat.download") }}
            </a>
            <img :src="image.url" :alt="image.filename" @click.stop />
        </div>
    </Teleport>
</template>

<script lang="ts" setup>
import { computed, onUnmounted, watch } from "vue";
import { closeLightbox, lightboxImage } from "../lib/lightbox";
import { t } from "@/i18n";

const image = computed(() => lightboxImage.value);

function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape") closeLightbox();
}

// Esc closes while the lightbox is open.
watch(image, (open) => {
    if (open) window.addEventListener("keydown", onKey);
    else window.removeEventListener("keydown", onKey);
});

onUnmounted(() => window.removeEventListener("keydown", onKey));
</script>

<style lang="scss" scoped>
.lightbox {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 2rem;
    background: rgba(0, 0, 0, 0.8);
    cursor: zoom-out;

    img {
        max-width: 100%;
        max-height: 100%;
        object-fit: contain;
        border-radius: 0.4rem;
    }
}

.download {
    position: absolute;
    top: 1rem;
    right: 1rem;
    padding: 0.4rem 0.8rem;
    border-radius: 0.5rem;
    background: var(--raised, #2a2735);
    color: var(--text, #efeeea);
    font-size: 0.85rem;
    text-decoration: none;

    &:hover {
        background: var(--action, #383547);
    }
}
</style>
