// The memory routes (api.md section 6) for the Memory page.
import { api } from "../../api";

export type MemoryType = "user" | "feedback" | "machine" | "project" | "reference";

/** One memory file as the daemon shows it (`MemoryView`). The core files are `user` and `machine`. */
export interface MemoryView {
  name: string;
  description: string;
  type: MemoryType;
  path: string;
  bytes: number;
  /** `YYYY-MM-DD`. */
  createdAt: string;
  updatedAt: string;
  source: "user" | "agent" | "capture" | "import";
  reviewed: boolean;
  /** The last day the memory counts: `memory_forget` and `replaces` set it. */
  validUntil?: string;
  /** The memory that replaced this one. */
  supersededBy?: string;
  /** The project folder of the turn that wrote it (memory.md section 12.1): its rule decides where the memory may go. */
  project?: string;
  /** Why its vector is not made: the project's rule refuses the embedding model (memory.md section 12.2). */
  notEmbedded?: string;
  /** How often its project's rule kept it out of a conversation since the daemon started (memory.md section 12.3). */
  withheld?: number;
  /** Of a held memory: the hash of the text shown, which an accept or an edit sends back as `expect` (memory.md section 11.1). */
  contentHash?: string;
  /** The file an imported memory was made from (import.md section 10): kept after it is accepted. Text of another tool's file. */
  origin?: { from: string; path: string; hash: string; at: string };
  /** The text of the file; a search does not send it. */
  content?: string;
}

/** `GET /api/memory/embedding` (memory.md section 9): the model that makes the vectors of memory search, and what can be chosen. */
export interface EmbeddingView {
  /** `<providerId>::<modelId>`; empty: none, search by words only. */
  model: string;
  /** False when the model in the settings is not one of the candidates (its provider or model is gone or switched off). */
  known: boolean;
  candidates: { ref: string; id: string; name: string; providerId: string; providerName: string; local: boolean }[];
  /** Memories with a vector of the model, and those waiting to be made again (a change of the model makes all of them stale). */
  index: { total: number; indexed: number; stale: number; refused?: number };
}

/** `GET /api/memory`. */
export interface MemoryOverview {
  /** settings.memory.enabled. */
  enabled: boolean;
  /** `user.md` and `machine.md`. */
  core: MemoryView[];
  /** The topic memories, the forgotten and replaced ones among them. */
  memories: MemoryView[];
  stats: { files: number; bytes: number; unreviewed: number; withheld?: number };
}

export interface MemoryDraft {
  name: string;
  description: string;
  type: MemoryType;
  content: string;
}

/** What `PUT /api/memory/:name` changes; a field left out keeps its value. */
export type MemoryPatch = Partial<Pick<MemoryDraft, "description" | "type" | "content">> & { reviewed?: boolean; expect?: string };

export const memoryApi = {
  overview: () => api.get<MemoryOverview>("/api/memory"),
  embedding: () => api.get<EmbeddingView>("/api/memory/embedding"),
  /** A memory of the owner's: reviewed from the start. A name the owner has already: 409. */
  create: (draft: MemoryDraft) => api.post<MemoryView>("/api/memory", draft),
  /** An edit makes the memory the owner's; `reviewed` alone only marks it seen. */
  update: (name: string, patch: MemoryPatch) => api.put<MemoryView>(`/api/memory/${encodeURIComponent(name)}`, patch),
  /** Out of recall from today on; the file stays. */
  forget: (name: string) => api.post<MemoryView>(`/api/memory/${encodeURIComponent(name)}/forget`, {}),
  /** Removes the file. A core file is refused (409). */
  remove: (name: string) => api.del(`/api/memory/${encodeURIComponent(name)}`),
};
