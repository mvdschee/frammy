import { ref } from "vue";
import { createGroup, deleteGroup, listGroups, updateGroup, type Group } from "../api/groups";

// Shared module state, mirroring useChat: the sidebar and dialogs work on the
// same groups list.
const groups = ref<Group[]>([]);

export function resetGroupsState(): void {
    groups.value = [];
}

export function useGroups() {
    async function loadGroups(): Promise<void> {
        groups.value = await listGroups();
    }

    async function add(name: string): Promise<Group> {
        const group = await createGroup({ name });
        groups.value = [...groups.value, group];
        return group;
    }

    async function rename(id: string, name: string): Promise<Group> {
        const updated = await updateGroup(id, { name });
        groups.value = groups.value.map((g) => (g.id === id ? updated : g));
        return updated;
    }

    async function remove(id: string): Promise<void> {
        await deleteGroup(id);
        groups.value = groups.value.filter((g) => g.id !== id);
    }

    return { groups, loadGroups, add, rename, remove };
}
