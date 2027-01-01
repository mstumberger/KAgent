// The library routes (local-models.md sections 9, 11 to 14) and what they answer.
import { api } from "../../api";
import type { Placement } from "./api";

export interface ModelsDir {
  path: string;
  setting: string;
  isDefault: boolean;
  exists: boolean;
  freeMb: number | null;
}

/** What a GGUF header says (local-models.md section 9). */
export interface GgufHeader {
  version: number;
  architecture: string;
  name: string | null;
  sizeLabel: string | null;
  parameters: number | null;
  quantisation: string | null;
  contextLength: number | null;
  blockCount: number | null;
  expertCount: number | null;
  hasChatTemplate: boolean;
  partial: boolean;
}

export interface Measured {
  tokensPerSecond: number;
  memoryMb: number | null;
  at: string;
}

/** A model of the llama.cpp router (local-models.md section 13.7). `failed`: it did not load; `exitCode` is its process's. */
export type RouterModelStatus = "loaded" | "sleeping" | "loading" | "unloaded" | "failed";

export interface RouterModel {
  id: string;
  path?: string | null;
  status: RouterModelStatus;
  failed: boolean;
  exitCode: number | null;
}

export type RouterState = "notInstalled" | "stopped" | "starting" | "running" | "failed";

/** `GET /api/local-models/router`. */
export interface RouterView {
  state: RouterState;
  port: number | null;
  error: string | null;
  restarts: number;
  skipped: string[];
  models: RouterModel[];
}

export interface LibraryFile {
  path: string;
  name: string;
  sizeMb: number;
  source: "downloaded" | "disk";
  header: GgufHeader | null;
  headerError: string | null;
  sizeLabel: string | null;
  roles: string[];
  hasProjector: boolean;
  sparse: boolean;
  placement: Placement;
  ollama?: { registered: boolean; name: string | null };
  /** Needs llama-server: split across cards, or part in RAM. */
  needsLlama?: boolean;
  /** Its model in the router, when the router has one for it. */
  router?: RouterModel | null;
  measured?: Measured | null;
}

export interface LibraryView {
  dir: ModelsDir;
  added: string[];
  files: LibraryFile[];
  /** KAgent's own files outside `kagent/` of the folder (the old layout): not loaded until the Move brings them in (models-folder.md section 4). */
  notInLayout?: string[];
}

export type DownloadState = "queued" | "downloading" | "paused" | "verifying" | "failed";

/** A download of one file of a Hub repository (local-models.md section 11). */
export interface Download {
  id: string;
  repo: string;
  file: string;
  dest: string;
  sizeBytes: number;
  sha256: string;
  doneBytes: number;
  state: DownloadState;
  error?: string;
  /** A download of local speech: it never resumes, so it is not paused either. */
  capped?: boolean;
}

export const downloadsApi = {
  list: () => api.get<{ downloads: Download[] }>("/api/local-models/downloads").then((r) => r.downloads),
  /** One row per file to fetch (every shard of a split model) and the shards already on disk that were linked (local-models.md 13B.3). */
  start: (repo: string, file: string) => api.post<{ rows: Download[]; linked: string[] }>("/api/local-models/downloads", { repo, file }),
  pause: (id: string) => api.post<void>(`/api/local-models/downloads/${encodeURIComponent(id)}/pause`),
  resume: (id: string) => api.post<void>(`/api/local-models/downloads/${encodeURIComponent(id)}/resume`),
  cancel: (id: string) => api.del<void>(`/api/local-models/downloads/${encodeURIComponent(id)}`),
};

export const routerApi = {
  view: () => api.get<RouterView>("/api/local-models/router"),
  load: (model: string) => api.post<void>("/api/local-models/router/load", { model }),
  unload: (model: string) => api.post<void>("/api/local-models/router/unload", { model }),
  start: () => api.post<void>("/api/local-models/router/start", {}),
  stop: (force = false) => api.post<void>("/api/local-models/router/stop", { force }),
  /** `waiting`: it restarts when the request that runs now has ended. */
  restart: () => api.post<{ waiting: boolean }>("/api/local-models/router/restart", {}),
  free: () => api.post<{ unloaded: string[]; failed: { id: string; why: string }[] }>("/api/local-models/router/free", {}),
};

export const libraryApi = {
  view: (offload = false) => api.get<LibraryView>(offload ? "/api/local-models/library?offload=1" : "/api/local-models/library"),
  add: (path: string) => api.post<{ path: string; found: number }>("/api/local-models/library/add", { path }),
  forget: (path: string) => api.del<void>("/api/local-models/library/add", { path }),
  /** Deletes the file; `sizeMb` is the size the owner was shown. */
  register: (path: string) => api.post<{ name: string }>("/api/local-models/library/ollama", { path }),
  unregister: (path: string) => api.del<void>("/api/local-models/library/ollama", { path }),
  measure: (path: string) => api.post<Measured>("/api/local-models/library/measure", { path }),
  remove: (path: string, sizeMb: number) => api.del<void>("/api/local-models/library/file", { path, sizeMb }),
};
