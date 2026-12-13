// Settings -> Projects (ui-settings.md section 24): the registry routes the page calls. Sessions and tickets use the routes that exist.
import { api, type AddedProject, type ProjectView } from "../../api";

/** `GET /api/projects`: the entries the owner added and the folders found under the roots that are not added. */
export interface ProjectsView {
  roots: string[];
  projects: ProjectView[];
  added: AddedProject[];
  available: ProjectView[];
  registryError?: string;
}

/** The fields `PATCH /api/projects/{name}` may change. */
export interface ProjectChange {
  hidden?: boolean;
  name?: string;
  coderProfile?: string;
  note?: string;
}

const enc = encodeURIComponent;

export const projectsApi = {
  list: () => api.get<ProjectsView>("/api/projects"),
  /** 201 with the entry; 400 for a folder the attach check refuses, 409 for a taken path or name. */
  add: (path: string, name?: string) => api.post<AddedProject>("/api/projects", name ? { path, name } : { path }),
  change: (name: string, change: ProjectChange) => api.patch<AddedProject>(`/api/projects/${enc(name)}`, change),
  remove: (name: string) => api.del<void>(`/api/projects/${enc(name)}`),
  /** The tickets of every project with their counts (`projects[].count`). */
  ticketCounts: () => api.get<{ projects: { path: string | null; count: number }[] }>("/api/tickets").then((r) => Object.fromEntries(r.projects.filter((p) => p.path).map((p) => [p.path as string, p.count]))),
};
