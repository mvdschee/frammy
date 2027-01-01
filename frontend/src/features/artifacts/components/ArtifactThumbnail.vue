<template>
    <img
        class="thumb-image"
        :class="{ loaded }"
        loading="lazy"
        decoding="async"
        :src="`/api/v1/artifacts/${artifactId}/thumbnail`"
        alt=""
        aria-hidden="true"
        @load="loaded = true"
        @error="loaded = false"
    />
    <slot v-if="!loaded" />
</template>

<script lang="ts" setup>
// One artifact card's stored screenshot, requested as a plain cookie-authed
// image. A missing or stale capture is produced on that request; a 404 keeps
// the slot's placeholder. No retries, tokens, or visibility listeners.
import { ref, watch } from "vue";

const props = defineProps<{ artifactId: string }>();
const loaded = ref(false);

watch(
    () => props.artifactId,
    () => {
        loaded.value = false;
    },
);
</script>

<style lang="scss" scoped>
.thumb-image {
    position: absolute;
    inset: 0;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: top left;
    background: #fff;
    opacity: 0;
    pointer-events: none;

    &.loaded {
        opacity: 1;
    }
}
</style>
