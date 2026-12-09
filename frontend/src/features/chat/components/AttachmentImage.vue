<template>
    <img v-if="url" :src="url" alt="" loading="lazy" />
</template>

<script lang="ts" setup>
import { onMounted, ref } from "vue";
import { attachmentUrl } from "../lib/attachments";

const props = defineProps<{ id: string }>();

const url = ref<string | null>(null);

onMounted(async () => {
    try {
        url.value = await attachmentUrl(props.id);
    } catch {
        // a missing/broken image renders nothing; the text stays readable
    }
});
</script>
