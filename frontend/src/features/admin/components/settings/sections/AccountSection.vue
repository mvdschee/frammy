<template>
    <div class="account">
        <h3 class="block-title">{{ t("settings.account") }}</h3>
        <dl class="rows" v-if="me">
            <div class="row">
                <dt>{{ t("settings.name") }}</dt>
                <dd v-if="!editing">
                    {{ me.name ?? "—" }}
                    <button class="edit" type="button" @click="startEdit">{{ t("page.editKey") }}</button>
                </dd>
                <dd v-else class="editor">
                    <input v-model="draft" type="text" :placeholder="t('settings.name')" @keyup.enter="save" />
                    <button class="save" type="button" :disabled="busy" @click="save">{{ t("page.saveKey") }}</button>
                    <button class="cancel" type="button" :disabled="busy" @click="cancelEdit">
                        {{ t("page.cancel") }}
                    </button>
                </dd>
            </div>
            <p v-if="error" role="alert" class="error">{{ t(error) }}</p>
            <div class="row">
                <dt>{{ t("settings.email") }}</dt>
                <dd>{{ me.email }}</dd>
            </div>
            <div class="row">
                <dt>{{ t("settings.role") }}</dt>
                <dd>{{ me.role === "admin" ? t("settings.roleAdmin") : t("settings.roleMember") }}</dd>
            </div>
        </dl>
    </div>
</template>

<script lang="ts" setup>
import { ref } from "vue";
import { t } from "@/i18n";
import { useAuth } from "@/features/auth/composables/useAuth";

// Account info from the session (/auth/me); the name is editable, the rest
// is read-only.
const { me, updateName } = useAuth();

const editing = ref(false);
const draft = ref("");
const busy = ref(false);
// Errors are i18n keys, rendered through t() — the ChatPage error pattern.
const error = ref<string | null>(null);

function startEdit(): void {
    draft.value = me.value?.name ?? "";
    editing.value = true;
    error.value = null;
}

function cancelEdit(): void {
    editing.value = false;
    error.value = null;
}

async function save(): Promise<void> {
    if (!draft.value.trim()) return;

    busy.value = true;
    error.value = null;

    try {
        await updateName(draft.value.trim());
        editing.value = false;
    } catch {
        error.value = "settings.nameSaveFailed";
    } finally {
        busy.value = false;
    }
}
</script>

<style lang="scss" scoped>
.block-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 1.1rem;
    margin: 0 0 0.4rem;
}

.rows {
    margin: 0;
    display: flex;
    flex-direction: column;

    .row {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
        gap: 1rem;
        padding: 0.7rem 0;
        border-bottom: 1px solid var(--border);

        &:last-of-type {
            border-bottom: none;
        }

        dt {
            color: var(--muted);
            font-size: 0.85rem;
        }

        dd {
            margin: 0;
            font-size: 0.9rem;
            text-align: right;
            overflow-wrap: anywhere;
        }
    }
}

.edit,
.cancel {
    border: none;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.85rem;
    cursor: pointer;
    text-decoration: underline;
    padding: 0;
    margin-left: 0.6rem;
}

.save {
    background: var(--text);
    color: var(--bg);
    border: none;
    padding: 0.35rem 0.7rem;
    font: inherit;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;
    border-radius: 0.4rem;

    &:disabled {
        opacity: 0.6;
        cursor: default;
    }
}

.editor {
    display: flex;
    align-items: center;
    gap: 0.5rem;

    input {
        background: var(--bg);
        border: 1px solid var(--border);
        color: var(--text);
        padding: 0.35rem 0.55rem;
        font: inherit;
        font-size: 0.9rem;
        outline: none;
        width: 12rem;

        &:focus {
            border-color: var(--accent);
        }

        // 16px on phones: iOS Safari zooms the viewport on focus otherwise
        @media all and (max-width: variables.$s) {
            font-size: 1rem;
        }
    }
}

.error {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0.2rem 0 0;
    text-align: right;
}
</style>
