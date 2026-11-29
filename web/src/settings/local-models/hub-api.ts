// The Hub routes of the model library (local-models.md section 10) and what they answer.
import { api } from "../../api";
import type { Placement } from "./api";

export interface Hit {
  id: string;
  author: string;
  downloads: number;
  likes: number;
  createdAt: string | null;
  license: string | null;
}

export interface SearchResult {
  items: Hit[];
  /** The cursor of the next page, or null. */
  next: string | null;
  /** A pasted link or author/repo: one repository, no search. */
  direct: boolean;
}

export interface HubFileRow {
  file: string;
  sizeMb: number;
  quantisation: string | null;
  sha256: string | null;
  parts: number | null;
  placement: Placement;
  downloadable: boolean;
  reason: string | null;
  exists: boolean;
  dest: string | null;
  fullPrecision: boolean;
  recommended?: boolean;
}

export interface RepoView {
  id: string;
  author: string;
  license: { id: string | null; warnings: string[] };
  gated: "no" | "auto" | "manual";
  tokenSet: boolean;
  baseModels: string[];
  tags: string[];
  downloads: number;
  likes: number;
  lastModified: string | null;
  architecture: string | null;
  contextLength: number | null;
  parameters: number | null;
  sparse: boolean;
  /** The repository's README as text: data, never markup. */
  card: string | null;
  cardCut: boolean;
  files: HubFileRow[];
  companions: { file: string; sizeMb: number; kind: string }[];
  storedIn: string;
  link: string;
}

export const hubApi = {
  search: (q: string, sort: "downloads" | "recent", cursor?: string | null) =>
    api.get<SearchResult>(`/api/local-models/hub/search?q=${encodeURIComponent(q)}&sort=${sort}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ""}`),
  repo: (id: string, offload = false) => api.get<RepoView>(`/api/local-models/hub/repo?id=${encodeURIComponent(id)}${offload ? "&offload=1" : ""}`),
  tokenSet: () => api.get<{ set: boolean }>("/api/local-models/hub/token").then((r) => r.set),
  saveToken: (token: string) => api.put<{ set: boolean }>("/api/local-models/hub/token", { token }),
  clearToken: () => api.del<void>("/api/local-models/hub/token"),
};

/** The https links in a card, as text to show: the card is data, so none is made a link by itself. */
export function linksIn(text: string, max = 12): string[] {
  const found = text.match(/https:\/\/[^\s<>()[\]"'`]+/g) ?? [];
  return [...new Set(found.map((l) => l.replace(/[.,;:!?]+$/, "")))].slice(0, max);
}

export interface PickFileRow {
  file: string;
  sizeMb: number;
  label: string;
  placement: Placement;
  downloaded: boolean;
  /** Tokens per second and memory, after the model has answered once; null until then. */
  measured: { tokensPerSecond: number; memoryMb: number | null; at: string } | null;
}

/** A model of the owner's own list (local-models.md section 12). */
export interface Pick {
  repo: string;
  note: string;
  license: string | null;
  licenseWarnings: string[];
  added: string | null;
  sparse: boolean;
  files: PickFileRow[];
}

export const picksApi = {
  list: (offload = false) => api.get<{ picks: Pick[] }>(offload ? "/api/local-models/picks?offload=1" : "/api/local-models/picks").then((r) => r.picks),
  add: (repo: string, file?: string) => api.post<{ repo: string }>("/api/local-models/picks", { repo, file }),
  note: (repo: string, note: string) => api.put<void>("/api/local-models/picks", { repo, note }),
  remove: (repo: string) => api.del<void>("/api/local-models/picks", { repo }),
  seed: () => api.post<{ added: number }>("/api/local-models/picks/seed"),
};
