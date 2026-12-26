<template>
    <div class="api-keys">
        <h3 class="block-title">{{ t("settings.apiKeys") }}</h3>
        <p class="intro">{{ t("page.apiKeysIntro") }}</p>

        <StatusNote :message="loaded && statusFailed ? t('page.keyStatusFailed') : null" tone="warning" />

        <p v-if="!loaded" class="note">{{ t("page.loading") }}</p>
        <template v-else>
            <div v-if="!statusFailed" class="summary">
                <span v-for="group in groups" :key="group.kind" class="summary-chip">
                    <span class="kind-dot" :class="`kind-${group.kind}`" aria-hidden="true" />
                    <span>{{ t(`providers.kind.${group.kind}`) }}</span>
                    <b>{{ summaryCount(group.providers) }}</b>
                </span>
            </div>

            <section
                v-for="group in groups"
                :key="group.kind"
                class="key-group"
                :aria-labelledby="`api-keys-${group.kind}`"
            >
                <header class="group-head">
                    <div class="group-title">
                        <span class="kind-dot" :class="`kind-${group.kind}`" aria-hidden="true" />
                        <h4 :id="`api-keys-${group.kind}`" class="group-name">
                            {{ t(`providers.kind.${group.kind}`) }}
                        </h4>
                    </div>
                    <span v-if="!statusFailed" class="group-count">{{ countText(group.providers) }}</span>
                </header>

                <div class="providers">
                    <div v-for="option in group.providers" :key="option.id" class="provider">
                        <div class="ident">
                            <span class="name">{{ option.label }}</span>
                            <span class="desc">{{ t(option.descriptionKey) }}</span>
                        </div>

                        <div class="control">
                            <input
                                :ref="(el) => setInputRef(option.id, el)"
                                v-model="keys[option.id]"
                                type="password"
                                :class="{ saved: statusKnown(option.id) && isSet(option.id) }"
                                :placeholder="placeholder(option)"
                                :aria-label="t('page.keyPlaceholder') + ': ' + option.label"
                                autocomplete="off"
                                autocapitalize="off"
                                spellcheck="false"
                                :disabled="saving"
                                @keyup.enter="save"
                            />
                            <button
                                class="btn btn-secondary edit"
                                type="button"
                                :disabled="saving"
                                :aria-label="t('page.editKey') + ': ' + option.label"
                                @click="edit(option.id)"
                            >
                                {{ t("page.editKey") }}
                            </button>
                        </div>

                        <div class="status">
                            <span class="state" :class="stateClass(option.id)">
                                <span class="dot" aria-hidden="true" />
                                {{ statusText(option) }}
                            </span>
                            <button
                                v-if="statusKnown(option.id) && isSet(option.id)"
                                class="remove"
                                type="button"
                                :disabled="saving || busy[option.id]"
                                @click="remove(option.id)"
                            >
                                {{ t("page.removeKey") }}
                            </button>
                        </div>

                        <StatusNote :message="error(option.id) ?? null" />
                    </div>
                </div>
            </section>

            <div class="commit">
                <p class="note">{{ t("page.apiKeysNote") }}</p>
                <button
                    class="btn btn-primary"
                    :class="{ pulse: dirty && !saving }"
                    type="button"
                    :disabled="saving || !dirty"
                    @click="save"
                >
                    {{ saving ? t("settings.saving") : t("settings.save") }}
                </button>
            </div>
        </template>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, reactive, ref } from "vue";
import { t } from "@/i18n";
import { toastSuccess } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import * as adminApi from "@/features/admin/api/admin";
import { KEY_PROVIDER_GROUPS, type ProviderOption } from "@/shared/config/providers";

// Per-account provider keys, grouped by what the key powers. The backend
// stores keys by provider id and only reports presence (never the value), so
// a saved key shows as masked dots in the field placeholder; typing replaces
// it. Every row shares one grid and one Save changes commits all edited rows.
const groups = KEY_PROVIDER_GROUPS;
const providers = groups.flatMap((group) => group.providers);
const MASK = "••••••••••••";

const keys = reactive<Record<string, string>>({});
const busy = reactive<Record<string, boolean>>({});
const errors = reactive<Record<string, string | undefined>>({});
const setProviders = ref<string[]>([]);
const loaded = ref(false);
const statusFailed = ref(false);
const saving = ref(false);
const inputs = reactive<Record<string, HTMLInputElement | null>>({});

// Keys are loaded when the section mounts; the modal re-creates it on every
// open, so the status is always fresh.
onMounted(async () => {
    try {
        const status = await adminApi.listKeys();
        setProviders.value = status.filter((s) => s.set).map((s) => s.provider);
    } catch {
        // Saving still works without the status; the warning says so.
        statusFailed.value = true;
    } finally {
        loaded.value = true;
    }
});

const dirty = computed(() => providers.some((option) => Boolean(keys[option.id]?.trim())));

function isSet(provider: string): boolean {
    return setProviders.value.includes(provider);
}

// A failed status fetch leaves every row unknown until a key is saved here.
function statusKnown(provider: string): boolean {
    return !statusFailed.value || isSet(provider);
}

function countText(options: ProviderOption[]): string {
    const set = options.filter((option) => isSet(option.id)).length;
    return t("page.keysSetCount").replace("{set}", String(set)).replace("{total}", String(options.length));
}

function summaryCount(options: ProviderOption[]): string {
    const set = options.filter((option) => isSet(option.id)).length;
    return t("page.keysSetSummary").replace("{set}", String(set)).replace("{total}", String(options.length));
}

// Status sits in its own column in words with a dot, never color alone.
// Green when a key is stored; muted when unset, optional-but-absent or unknown.
function statusText(option: ProviderOption): string {
    if (!statusKnown(option.id)) return t("page.keyStatusUnknown");
    if (isSet(option.id)) return t("page.keySet");
    return option.keyOptional ? t("page.keyOptional") : t("page.keyUnset");
}

function stateClass(provider: string): string {
    return statusKnown(provider) && isSet(provider) ? "set" : "unset";
}

// A saved key is never sent back to the browser, so the field shows masked
// dots until the user types a replacement.
function placeholder(option: ProviderOption): string {
    if (statusKnown(option.id) && isSet(option.id)) return MASK;
    return option.placeholder ?? t("page.keyPlaceholder");
}

function setInputRef(provider: string, el: unknown): void {
    inputs[provider] = el instanceof HTMLInputElement ? el : null;
}

function error(provider: string): string | undefined {
    return errors[provider];
}

// The key is never sent back, so the row is always editable: Edit focuses the
// field to type a replacement.
function edit(provider: string): void {
    inputs[provider]?.focus();
}

// Commits every field with a typed key; failed rows keep their value and error.
async function save(): Promise<void> {
    if (!dirty.value || saving.value) return;
    saving.value = true;
    let failed = false;
    for (const option of providers) {
        const value = keys[option.id]?.trim();
        if (!value) continue;
        busy[option.id] = true;
        errors[option.id] = undefined;
        try {
            await adminApi.setKey(option.id, value);
            if (!isSet(option.id)) setProviders.value = [...setProviders.value, option.id];
            keys[option.id] = "";
        } catch {
            errors[option.id] = t("page.keySaveFailed");
            failed = true;
        } finally {
            busy[option.id] = false;
        }
    }
    saving.value = false;
    if (!failed) toastSuccess("settings.saved");
}

async function remove(provider: string): Promise<void> {
    busy[provider] = true;
    errors[provider] = undefined;
    try {
        await adminApi.deleteKey(provider);
        setProviders.value = setProviders.value.filter((p) => p !== provider);
        keys[provider] = "";
    } catch {
        errors[provider] = t("page.keyRemoveFailed");
    } finally {
        busy[provider] = false;
    }
}
</script>

<style lang="scss" scoped>
.api-keys {
    container-type: inline-size;
}

.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.intro {
    color: var(--muted);
    margin: 0 0 0.6rem;
    font-size: 0.85rem;
    line-height: 1.5;
    max-width: 62ch;
}

.summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0.9rem 0 0;

    .summary-chip {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        padding: 0.3rem 0.65rem;
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        background: var(--bg);
        color: var(--muted);
        font-size: 0.78rem;
        white-space: nowrap;

        b {
            color: var(--text);
            font-weight: 600;
            font-variant-numeric: tabular-nums;
        }
    }
}

.key-group {
    margin-top: 1.4rem;
}

.group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding-bottom: 0.45rem;
    border-bottom: 1px solid var(--border);

    .group-title {
        display: flex;
        align-items: center;
        gap: 0.5rem;
        min-width: 0;
    }

    .group-name {
        margin: 0;
        font-size: 0.7rem;
        font-weight: 600;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text);
    }

    .group-count {
        color: var(--muted);
        font-size: 0.78rem;
        font-variant-numeric: tabular-nums;
    }
}

.providers {
    display: flex;
    flex-direction: column;
}

// One grid for every row and every group: identity, field + Show, status.
// Fixed control and status widths keep every column aligned down the page.
.provider {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 16.5rem 8rem;
    align-items: center;
    gap: 0.5rem 1rem;
    padding: 0.8rem 0.2rem;

    & + .provider {
        border-top: 1px solid color-mix(in oklab, var(--border) 60%, transparent);
    }

    :deep(.status-note) {
        grid-column: 1 / -1;
        margin: 0;
    }
}

.ident {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;

    .name {
        color: var(--text);
        font-size: 0.95rem;
        font-weight: 600;
        overflow-wrap: anywhere;
    }

    .desc {
        color: var(--muted);
        font-size: 0.8rem;
        line-height: 1.4;
        overflow-wrap: anywhere;
    }
}

.control {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;

    input {
        flex: 1;
        min-width: 0;
        height: 2.5rem;
        background: var(--bg);
        border: 1px solid var(--border);
        border-radius: 0.5rem;
        color: var(--text);
        padding: 0 0.7rem;
        font: inherit;
        font-size: 0.85rem;
        outline: none;
        transition:
            border-color 0.15s ease-out,
            box-shadow 0.15s ease-out;

        &::placeholder {
            color: var(--muted);
            opacity: 0.75;
        }

        // Saved key: dots fill the field the way a masked value would, without
        // the key ever leaving the server.
        &.saved::placeholder {
            color: var(--text);
            opacity: 0.82;
            letter-spacing: 0.08em;
        }

        &:focus {
            border-color: var(--accent);
            box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 28%, transparent);
        }

        &:disabled {
            opacity: 0.6;
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }

    .edit {
        flex-shrink: 0;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-width: 5.5rem;
        height: 2.5rem;
        padding: 0 0.6rem;
        font-size: 0.85rem;
    }
}

.status {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    justify-content: center;
    gap: 0.15rem;
    min-width: 0;

    .state {
        display: inline-flex;
        align-items: center;
        gap: 0.35rem;
        font-size: 0.78rem;
        color: var(--muted);
        white-space: nowrap;

        .dot {
            width: 0.4rem;
            height: 0.4rem;
            border-radius: 50%;
            background: currentColor;
        }

        &.set {
            color: var(--ok);
        }
    }

    .remove {
        border: none;
        background: none;
        padding: 0;
        color: var(--muted);
        font: inherit;
        font-size: 0.72rem;
        line-height: 1.2;
        text-decoration: underline;
        text-underline-offset: 2px;
        cursor: pointer;

        &:hover:not(:disabled) {
            color: var(--text);
        }

        &:disabled {
            opacity: 0.6;
            cursor: default;
        }
    }
}

.commit {
    // Stays in view while the provider list scrolls, like the panel footer.
    position: sticky;
    bottom: env(safe-area-inset-bottom, 0px);
    z-index: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    flex-wrap: wrap;
    margin-top: 1.4rem;
    padding: 0.7rem 0 0.2rem;
    background: var(--raised);

    // Covers the scroll area's bottom padding while pinned, so rows do not
    // peek out below the footer.
    &::after {
        content: "";
        position: absolute;
        inset-inline: 0;
        top: 100%;
        height: calc(1.4rem + env(safe-area-inset-bottom, 0px));
        background: var(--raised);
    }

    .note {
        color: var(--muted);
        font-size: 0.8rem;
        line-height: 1.45;
        margin: 0;
    }

    .btn {
        margin-left: auto;
        padding-inline: 1.2rem;

        &.pulse {
            animation: save-pulse 1.2s ease-in-out infinite;
        }
    }
}

@keyframes save-pulse {
    0%,
    100% {
        opacity: 1;
    }
    50% {
        opacity: 0.65;
    }
}

// The settings panel narrows below ~43rem of content: identity takes the full
// row, then the control sits beside the status. On phones everything stacks.
@container (max-width: 43rem) {
    .provider {
        grid-template-columns: minmax(0, 1fr) minmax(4.5rem, auto);
        gap: 0.6rem 0.75rem;
    }

    .ident {
        grid-column: 1 / -1;
    }

    .control {
        grid-column: 1;
    }

    .status {
        grid-column: 2;
    }
}

@container (max-width: 30rem) {
    .provider {
        grid-template-columns: minmax(0, 1fr);
    }

    .control,
    .status {
        grid-column: 1;
    }

    .status {
        flex-direction: row;
        align-items: center;
        justify-content: space-between;
    }
}

@media all and (max-width: variables.$s) {
    .control .edit {
        min-width: 4.75rem;
    }
}

@media (pointer: coarse) {
    .remove {
        padding-block: 0.6rem;
        margin-block: -0.6rem;
    }
}

@media (prefers-reduced-motion: reduce) {
    .pulse {
        animation: none;
    }
}

.note {
    color: var(--muted);
    font-size: 0.8rem;
    margin: 0;
    line-height: 1.45;
}
</style>
