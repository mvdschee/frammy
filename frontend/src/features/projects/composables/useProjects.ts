import { ref } from "vue";
import { createProject, deleteProject, getProject, listProjects, updateProject, type Project } from "../api/projects";

// Shared module state, mirroring useChat: the sidebar, library and project
// page work on the same projects list.
const projects = ref<Project[]>([]);

export function resetProjectsState(): void {
    projects.value = [];
}

export function useProjects() {
    async function loadProjects(): Promise<void> {
        projects.value = await listProjects();
    }

    async function add(title: string): Promise<Project> {
        const project = await createProject({ title });
        projects.value = [project, ...projects.value];
        return project;
    }

    async function refresh(id: string): Promise<Project> {
        const project = await getProject(id);
        const exists = projects.value.some((p) => p.id === id);
        projects.value = exists ? projects.value.map((p) => (p.id === id ? project : p)) : [project, ...projects.value];
        return project;
    }

    async function save(
        id: string,
        payload: { title?: string; description?: string | null; instruction?: string | null },
    ): Promise<Project> {
        const updated = await updateProject(id, payload);
        projects.value = projects.value.map((p) => (p.id === id ? updated : p));
        return updated;
    }

    async function remove(id: string): Promise<void> {
        await deleteProject(id);
        projects.value = projects.value.filter((p) => p.id !== id);
    }

    return { projects, loadProjects, add, refresh, save, remove };
}
