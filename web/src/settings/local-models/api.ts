// The local models routes (local-models.md sections 1 and 3) and what they answer.
import { api } from "../../api";
import type { RouterView } from "./library-api";

export type Job = "chat" | "vision" | "embedding" | "stt";
export type Fit = "fits" | "tight" | "tooBig" | "slow";
/** The settings that can name a model. */
export type UsedFor = "chatModel" | "fastModel" | "fallbackModel" | "visionModel" | "liveModel";

export interface Pull {
  id: string;
  state: "queued" | "pulling" | "failed";
  doneMb: number;
  totalMb: number;
  error?: string;
}

export interface Gpu {
  name: string;
  vramTotalMb: number;
  vramFreeMb: number;
  source: string;
}

export type PlaceClass = "oneCard" | "allCards" | "offload" | "cpu" | "tooBig";

/** Where a model can live (local-models.md section 8). */
export interface Placement {
  class: PlaceClass;
  needMb: number;
  gpuMb: number;
  ramMb: number;
  offloadPossible: boolean;
  note: string | null;
}

/** One entry of the shipped list with what this machine says about it. */
export interface Recommended {
  id: string;
  name: string;
  jobs: Job[];
  sizeMb: number;
  vramMb: number;
  context: number;
  tools: boolean;
  languages: string[];
  note: string;
  engine: "ollama" | "whisper" | "llama";
  downloadable: boolean;
  fit: Fit;
  /** "<n> MB are in use by other programs at the moment". */
  fitNote: string | null;
  /** The jobs this entry is the Recommended pick of. */
  recommendedFor: Job[];
  installed: boolean;
  installedId: string | null;
  /** `provider::model`, when the Models page has a row for it. */
  ref: string | null;
  usedFor: UsedFor[];
  /** Absent in an older daemon's answer. */
  placement?: Placement;
  sparse?: boolean;
  /** A llama entry (local-models.md section 13B.2): what the machine must have, in words. */
  needs?: string | null;
  /** A llama entry: the Hub repository and the file (the first shard of a split model). */
  repo?: string;
  file?: string;
  /** A llama entry: the repository paths of every file (each shard), the number of parts (null for one file), how many are found. */
  files?: string[];
  parts?: number | null;
  have?: number;
  /** A llama entry: its files under the models folder, their size in MB, and the router's id of its first file. */
  paths?: string[];
  installedMb?: number;
  /** A file of it the Move would bring from the old folder (models-folder.md section 13): shown in place of Install. */
  inOldFolder?: string | null;
  preset?: string | null;
}

/** `llama-server` as this machine has it (local-models.md section 13). */
export interface LlamaServer {
  installed: boolean;
  path: string | null;
  options: string[];
  /** Options this version lacks. */
  missing: string[];
  /** What to install when it is not there, or why the one found is not used (then `path` names it). */
  hint: string | null;
  /** The llama.cpp router KAgent runs with it (absent in an older daemon's answer). */
  router?: RouterView;
}

export interface Installed {
  id: string;
  sizeMb: number;
  jobs: Job[];
  listed: boolean;
  ref: string | null;
  usedFor: UsedFor[];
}

/** `GET /api/local-models`. */
export interface LocalModelsView {
  ollama: { reachable: boolean; version: string | null; baseUrl: string };
  /** Absent in an older daemon's answer. */
  runtimes?: { llamaServer: LlamaServer };
  gpu: Gpu | null;
  /** Every card, in order (absent in an older daemon's answer: then `gpu` is the one). */
  gpus?: Gpu[];
  vramSumMb?: number;
  ramTotalMb: number;
  ramFreeMb?: number;
  installed: Installed[];
  recommended: Recommended[];
  pulls: Pull[];
}

export const localModelsApi = {
  view: (offload = false) => api.get<LocalModelsView>(offload ? "/api/local-models?offload=1" : "/api/local-models"),
  pull: (id: string) => api.post<{ id: string; pulls: Pull[] }>("/api/local-models/pull", { id }),
  cancel: (id: string) => api.del<void>(`/api/local-models/pull/${encodeURIComponent(id)}`),
  remove: (id: string) => api.del<void>(`/api/local-models/${encodeURIComponent(id)}`),
  /** A llama entry: unloaded from the router, then its files deleted; `sizeMb` is the size the owner was shown. */
  removeCatalog: (id: string, sizeMb: number) => api.del<void>("/api/local-models/catalog", { id, sizeMb }),
};

/** 3300 -> "3.2 GB", 274 -> "274 MB". */
export function size(mb: number): string {
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`;
}

/** The cards of an answer, whether or not the daemon listed them all. */
export function cardsOf(view: LocalModelsView): Gpu[] {
  return view.gpus ?? (view.gpu ? [view.gpu] : []);
}
