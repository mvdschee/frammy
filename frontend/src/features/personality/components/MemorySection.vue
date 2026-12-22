<template>
    <section class="memory">
        <template v-if="view === 'rows'">
            <h3 class="block-title">{{ t("settings.memoryTitle") }}</h3>

            <div class="row">
                <div class="row-text">
                    <h4 class="row-title">{{ t("settings.memoryOpenRow") }}</h4>
                    <p class="row-hint">{{ t("settings.memoryOpenRowHint") }}</p>
                </div>
                <button class="btn btn-secondary row-action" type="button" :disabled="busy" @click="showList">
                    {{ t("settings.memoryOpen") }}
                </button>
            </div>

            <div class="row">
                <div class="row-text">
                    <h4 class="row-title">{{ t("settings.importRow") }}</h4>
                    <p class="row-hint">{{ t("settings.importRowHint") }}</p>
                </div>
                <button class="btn btn-secondary row-action" type="button" :disabled="busy" @click="pick">
                    {{ importing ? t("settings.importing") : t("settings.importPick") }}
                </button>
            </div>
            <p v-if="importResult" class="result" role="status">{{ importResult }}</p>
            <ul v-if="skipped.length" class="skipped">
                <li v-for="file in skipped" :key="file.path">{{ file.path }} — {{ file.reason }}</li>
            </ul>

            <div class="row">
                <div class="row-text">
                    <h4 class="row-title">{{ t("settings.exportRow") }}</h4>
                    <p class="row-hint">{{ t("settings.exportRowHint") }}</p>
                </div>
                <button class="btn btn-secondary row-action" type="button" :disabled="busy" @click="exportAll">
                    {{ exporting ? t("settings.exporting") : t("settings.exportPick") }}
                </button>
            </div>

            <StatusNote :message="error ? t(error) : null" />

            <input
                ref="picker"
                type="file"
                class="hidden"
                multiple
                webkitdirectory
                aria-hidden="true"
                @change="onPicked"
            />
        </template>

        <!-- The deeper views teleport into the settings modal's takeover
             layer, so the memory browser replaces the whole panel instead
             of appearing inline under the rows. -->
        <Teleport to="#settings-layer">
            <div v-if="view === 'list'" class="level">
                <nav class="crumbs" :aria-label="t('settings.memoryTitle')">
                    <button class="crumb" type="button" @click="backToRows">
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M15 18l-6-6 6-6" />
                        </svg>
                        {{ t("settings.memoryTitle") }}
                    </button>
                    <span class="crumb-sep">/</span>
                    <span class="crumb-here">{{ t("settings.memories") }}</span>
                </nav>

                <p class="hint">{{ t("settings.memoriesHint") }}</p>

                <div v-if="groups.length" class="groups">
                    <section v-for="group in groups" :key="group.name" class="group">
                        <h4 class="group-name">{{ group.label }}</h4>
                        <ul class="list">
                            <li v-for="row in group.files" :key="row.file.path" class="item">
                                <button class="open" type="button" @click="openMemory(row.file)">
                                    <span class="open-title">{{ row.title }}</span>
                                    <span class="open-desc">{{ row.description }}</span>
                                    <span class="open-date">{{ row.date }}</span>
                                </button>
                                <button
                                    class="remove"
                                    type="button"
                                    :aria-label="t('settings.memoryRemove')"
                                    :disabled="busy"
                                    @click="removeMemory(row.file.path)"
                                >
                                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                                        <path d="M18 6L6 18M6 6l12 12" />
                                    </svg>
                                </button>
                            </li>
                        </ul>
                    </section>
                </div>
                <p v-else class="hint">{{ t("settings.memoriesEmpty") }}</p>

                <StatusNote :message="error ? t(error) : null" />
            </div>

            <div v-else-if="view === 'edit'" class="level">
                <nav class="crumbs" :aria-label="t('settings.memories')">
                    <button class="crumb" type="button" @click="showList">
                        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                            <path d="M15 18l-6-6 6-6" />
                        </svg>
                        {{ t("settings.memories") }}
                    </button>
                    <span class="crumb-sep">/</span>
                    <span class="crumb-here mono">{{ editingPath }}</span>
                </nav>

                <textarea
                    v-model="editContent"
                    class="editor mono"
                    rows="14"
                    :aria-label="t('settings.memoryEditor')"
                ></textarea>
                <div class="actions">
                    <button class="btn btn-primary" type="button" :disabled="busy" @click="saveMemoryFile">
                        {{ busy ? t("page.saving") : t("page.saveKey") }}
                    </button>
                </div>

                <StatusNote :message="error ? t(error) : null" />
            </div>
        </Teleport>
    </section>
</template>

<script lang="ts" setup>
// The memory area, navigated like a settings page one level deeper: the
// rows view holds one row per action (the tree, import, export); the list
// and edit views teleport into the settings modal's takeover layer, so
// they cover the whole panel. Memories are only written by the assistant's
// save_memory tool and by imports — no hand authoring. The server maps
// import paths into the memory tree's taxonomy and reports the files it
// skipped.
import { computed, onMounted, ref } from "vue";
import { t, useLang } from "@/i18n";
import { formatDate, toErrorKey } from "@/shared/utils";
import { toastSuccess, toastUndo } from "@/shared/composables/useToast";
import StatusNote from "@/shared/components/StatusNote.vue";
import { deleteMemory, exportMemories, importMemories, listMemories, restoreMemory, saveMemory } from "../api/memories";
import type { ImportSkippedDto, MemoryFileDto } from "../api/memories";

// Mirrors the server's per-file cap: oversized files are filtered on the
// client so one huge file cannot fail the whole import request.
const FILE_MAX_BYTES = 64 * 1024;

const TAXONOMY_FOLDERS = new Set(["people", "projects", "topics", "areas"]);

type View = "rows" | "list" | "edit";
const view = ref<View>("rows");

const busy = ref(false);
const error = ref<string | null>(null);

const memories = ref<MemoryFileDto[]>([]);

// The memory file currently open for editing, plus its draft content.
const editingPath = ref<string | null>(null);
const editContent = ref("");

const importing = ref(false);
const exporting = ref(false);
const importResult = ref<string | null>(null);
const skipped = ref<ImportSkippedDto[]>([]);
const picker = ref<HTMLInputElement | null>(null);

// Files grouped by their top-level folder, rendered Claude-style: a row per
// memory with its title, a one-line description and the last-updated date.
// Title and description come from the file's YAML frontmatter (`name`,
// `description`), falling back to the filename and the first body line —
// the same lenient read the server does for the agent's index.
interface MemoryRow {
    file: MemoryFileDto;
    title: string;
    description: string;
    date: string;
}

const language = useLang();

const GROUP_ORDER = ["people", "projects", "topics", "areas"];
const GROUP_KEYS: Record<string, string> = {
    people: "settings.memoriesGroupPeople",
    projects: "settings.memoriesGroupProjects",
    topics: "settings.memoriesGroupTopics",
    areas: "settings.memoriesGroupAreas",
};

// A lenient frontmatter read: the value of `key:` between the `---` markers,
// unquoted. No full YAML — the format is fixed by the save_memory tool.
function frontmatterValue(content: string, key: string): string | null {
    const lines = content.split("\n");
    if ((lines[0] ?? "").trim() !== "---") return null;
    for (let i = 1; i < lines.length; i++) {
        const line = lines[i];
        if (line.trim() === "---") break;
        const match = line.match(new RegExp(`^\\s*${key}:\\s*(.+)$`));
        if (match) {
            let value = match[1].trim();
            if (value.length > 1 && value.startsWith('"') && value.endsWith('"')) value = value.slice(1, -1);
            return value || null;
        }
    }
    return null;
}

// The first prose line of the body, skipping frontmatter and headings.
function bodyDescription(content: string): string | null {
    const lines = content.split("\n");
    let i = 0;
    if ((lines[0] ?? "").trim() === "---") {
        for (i = 1; i < lines.length; i++) {
            if (lines[i].trim() === "---") {
                i++;
                break;
            }
        }
    }
    for (; i < lines.length; i++) {
        const line = lines[i].trim();
        if (!line || line.startsWith("#")) continue;
        return line;
    }
    return null;
}

// "arr-replacement.md" → "Arr Replacement"
function titleFromPath(path: string): string {
    const base = (path.split("/").pop() ?? path).replace(/\.md$/i, "");
    return base.replace(/[-_]+/g, " ").replace(/\S+/g, (word) => word.charAt(0).toUpperCase() + word.slice(1));
}

function toRow(file: MemoryFileDto): MemoryRow {
    const updated = new Date(file.updated_at);
    return {
        file,
        title: frontmatterValue(file.content, "name") ?? titleFromPath(file.path),
        description: frontmatterValue(file.content, "description") ?? bodyDescription(file.content) ?? "",
        date: Number.isNaN(updated.getTime())
            ? ""
            : t("settings.memoryUpdated").replace("{date}", formatDate(file.updated_at, language.value)),
    };
}

const groups = computed(() => {
    const byFolder = new Map<string, MemoryRow[]>();
    for (const file of memories.value) {
        const folder = file.path.includes("/") ? file.path.split("/")[0] : "";
        const list = byFolder.get(folder) ?? [];
        list.push(toRow(file));
        byFolder.set(folder, list);
    }
    return [...byFolder.entries()]
        .sort(([a], [b]) => {
            if (a === "") return -1;
            if (b === "") return 1;
            const ai = GROUP_ORDER.indexOf(a.toLowerCase());
            const bi = GROUP_ORDER.indexOf(b.toLowerCase());
            if (ai !== bi) return (ai === -1 ? GROUP_ORDER.length : ai) - (bi === -1 ? GROUP_ORDER.length : bi);
            return a.localeCompare(b);
        })
        .map(([folder, files]) => ({
            name: folder,
            label: folder ? t(GROUP_KEYS[folder.toLowerCase()] ?? "settings.memoriesRoot") : t("settings.memoriesRoot"),
            files: files.sort((a, b) => a.title.localeCompare(b.title)),
        }));
});

onMounted(() => {
    void loadMemories();
});

async function loadMemories(): Promise<void> {
    try {
        memories.value = await listMemories();
    } catch {
        // A failed list must not block the editor; writes retry on use.
    }
}

function mapError(e: unknown, fallback: string): void {
    error.value = toErrorKey(e, fallback);
}

function showList(): void {
    void loadMemories();
    view.value = "list";
}

function backToRows(): void {
    error.value = null;
    view.value = "rows";
}

function openMemory(file: MemoryFileDto): void {
    editingPath.value = file.path;
    editContent.value = file.content;
    view.value = "edit";
}

async function saveMemoryFile(): Promise<void> {
    if (!editingPath.value) return;
    busy.value = true;
    error.value = null;
    try {
        const file = await saveMemory(editingPath.value, editContent.value);
        memories.value = memories.value
            .filter((memory) => memory.path !== file.path)
            .concat(file)
            .sort((a, b) => a.path.localeCompare(b.path));
        toastSuccess("settings.saved");
    } catch (e) {
        mapError(e, "settings.memorySaveFailed");
    } finally {
        busy.value = false;
    }
}

async function removeMemory(path: string): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
        const removed = memories.value.find((memory) => memory.path === path);
        await deleteMemory(path);
        memories.value = memories.value.filter((memory) => memory.path !== path);
        // The server moved the file to its trash; the undo moves it back.
        if (removed) {
            toastUndo(t("settings.memoryDeleted"), "common.undo", () => {
                void restoreMemoryFile(removed);
            });
        }
    } catch (e) {
        mapError(e, "settings.memoryDeleteFailed");
    } finally {
        busy.value = false;
    }
}

async function restoreMemoryFile(removed: MemoryFileDto): Promise<void> {
    try {
        await restoreMemory(removed.path);
        memories.value = [...memories.value, removed].sort((a, b) => a.path.localeCompare(b.path));
    } catch (e) {
        mapError(e, "settings.memoryRestoreFailed");
    }
}

// --- Import ---

function pick(): void {
    importResult.value = null;
    skipped.value = [];
    picker.value?.click();
}

// The path one picked file is imported as: relative to the picked folder
// (`webkitRelativePath` minus its shared root), unless that root is itself a
// taxonomy folder — picking a folder named `people` must keep its files
// inside `people/`.
function clientPath(file: File, sharedRoot: string | null): string {
    const raw = file.webkitRelativePath || file.name;
    const parts = raw.split("/");
    if (sharedRoot && parts.length > 1) return parts.slice(1).join("/");
    return parts[parts.length - 1];
}

async function onPicked(event: Event): Promise<void> {
    const input = event.target as HTMLInputElement;
    const picked = Array.from(input.files ?? []);
    input.value = "";
    if (!picked.length) return;

    importing.value = true;
    busy.value = true;
    error.value = null;
    try {
        const relative = picked.map((file) => file.webkitRelativePath || file.name);
        const roots = new Set(relative.filter((path) => path.includes("/")).map((path) => path.split("/")[0]));
        const sharedRoot =
            roots.size === 1 && !TAXONOMY_FOLDERS.has([...roots][0].toLowerCase()) ? [...roots][0] : null;

        const markdown = picked.filter((file) => file.name.toLowerCase().endsWith(".md"));
        const localSkips: ImportSkippedDto[] = markdown
            .filter((file) => file.size > FILE_MAX_BYTES)
            .map((file) => ({
                path: clientPath(file, sharedRoot),
                reason: t("settings.importSkipTooLarge"),
            }));

        const files = await Promise.all(
            markdown
                .filter((file) => file.size <= FILE_MAX_BYTES)
                .map(async (file) => ({
                    path: clientPath(file, sharedRoot),
                    content: await file.text(),
                })),
        );

        const report = files.length ? await importMemories(files) : { imported: [], skipped: [] };
        skipped.value = [...localSkips, ...report.skipped];
        importResult.value = skipped.value.length
            ? t("settings.importDoneWithSkips")
                  .replace("{n}", String(report.imported.length))
                  .replace("{s}", String(skipped.value.length))
            : t("settings.importDone").replace("{n}", String(report.imported.length));

        await loadMemories();
    } catch (e) {
        mapError(e, "settings.importFailed");
    } finally {
        importing.value = false;
        busy.value = false;
    }
}

// --- Export ---

async function exportAll(): Promise<void> {
    exporting.value = true;
    busy.value = true;
    error.value = null;
    try {
        const objectUrl = URL.createObjectURL(await exportMemories());
        const anchor = document.createElement("a");
        anchor.href = objectUrl;
        anchor.download = "memories.zip";
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
        URL.revokeObjectURL(objectUrl);
    } catch (e) {
        mapError(e, "settings.exportFailed");
    } finally {
        exporting.value = false;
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

.hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0 0 0.8rem;
}

// The teleported deeper views fill the takeover layer of the settings modal
.level {
    min-height: 100%;
    padding: 1.2rem 1.4rem;
    padding-bottom: calc(1.2rem + env(safe-area-inset-bottom, 0px));
}

.crumbs {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 1rem;
    min-width: 0;

    .crumb {
        display: inline-flex;
        align-items: center;
        gap: 0.25rem;
        flex-shrink: 0;
        background: none;
        border: none;
        color: var(--muted);
        font: inherit;
        font-size: 0.9rem;
        cursor: pointer;
        padding: 0.2rem 0.3rem;
        border-radius: 0.35rem;

        &:hover {
            color: var(--text);
            background: var(--hover);
        }
    }

    .icon {
        width: 0.9rem;
        height: 0.9rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .crumb-sep {
        color: var(--muted);
        font-size: 0.85rem;
    }

    .crumb-here {
        color: var(--text);
        font-size: 0.9rem;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;

        &.mono {
            font-family: var(--font-mono);
            font-size: 0.8rem;
        }
    }
}

.row {
    display: flex;
    align-items: center;
    gap: 1rem;
    padding: 0.9rem 0;
    border-bottom: 1px solid var(--border);
}

.row-text {
    flex: 1;
    min-width: 0;
}

.row-title {
    font: inherit;
    font-size: 0.9rem;
    font-weight: 600;
    margin: 0;
}

.row-hint {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0.15rem 0 0;
}

.row-action {
    flex-shrink: 0;
}

.groups {
    margin-top: 0.6rem;
}

.group-name {
    color: var(--muted);
    font: inherit;
    font-size: 0.75rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    margin: 0.8rem 0 0.2rem;
}

.list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
    gap: 0.6rem;
}

.item {
    position: relative;
    display: flex;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
}

.open {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.25rem;
    text-align: left;
    background: none;
    border: none;
    color: var(--text);
    font: inherit;
    cursor: pointer;
    padding: 0.65rem 2.2rem 0.65rem 0.8rem;

    .open-title {
        font-size: 0.9rem;
        font-weight: 600;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        max-width: 100%;
    }

    .open-desc {
        min-width: 0;
        color: var(--muted);
        font-size: 0.85rem;
        overflow: hidden;
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 2;
    }

    .open-date {
        color: var(--muted);
        font-size: 0.8rem;
        white-space: nowrap;
        margin-top: auto;
    }

    &:hover .open-title {
        color: var(--accent);
    }
}

.remove {
    position: absolute;
    top: 0.45rem;
    right: 0.45rem;
    display: grid;
    place-items: center;
    width: 1.6rem;
    height: 1.6rem;
    border: none;
    border-radius: 0.35rem;
    background: none;
    color: var(--muted);
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--danger);
    }

    .icon {
        width: 0.8rem;
        height: 0.8rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

.editor {
    width: 100%;
    max-width: 100%;
    min-height: 14rem;
    resize: vertical;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    line-height: 1.5;
    padding: 0.6rem 0.7rem;
    outline: none;

    &.mono {
        font-family: var(--font-mono);
        font-size: 0.8rem;
    }

    &:focus {
        border-color: var(--accent);
    }

    // 16px on phones: iOS Safari zooms the viewport on focus otherwise
    @media all and (max-width: variables.$s) {
        font-size: 1rem;
    }
}

.actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 0.8rem;
}

.result {
    color: var(--muted);
    font-size: 0.85rem;
    margin: 0.4rem 0 0;
}

.skipped {
    list-style: none;
    margin: 0.3rem 0 0;
    padding: 0;
    color: var(--muted);
    font-size: 0.8rem;

    li {
        padding: 0.15rem 0;
        overflow-wrap: anywhere;
    }
}

.hidden {
    display: none;
}
</style>
