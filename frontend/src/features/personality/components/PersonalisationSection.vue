<template>
    <div class="personalisation">
        <InstructionsSection />
        <MemorySection />
    </div>
</template>

<script lang="ts" setup>
// The personalisation nav section: the personal instruction every chat runs
// on, plus the account's memory files. Split into two blocks, settings-page
// style: an instructions editor and a memory area with one row per action.
import InstructionsSection from "./InstructionsSection.vue";
import MemorySection from "./MemorySection.vue";
</script>

<style lang="scss" scoped>
.personalisation {
    display: flex;
    flex-direction: column;
    gap: 1.6rem;
}
</style>
