// The local models routes (local-models.md sections 1 and 3) and what they answer.
import { api, type NewProvider } from "../../api";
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

/** The owner's own llama-server (local-models.md section 13.1a): seen in the process list, never asked anything. */
export interface OwnServer {
  state: "running" | "noPort" | "stopped";
  unit: string | null;
  scope: string | null;
  /** `http://127.0.0.1:8080/v1`, while it listens. */
  url: string | null;
  /** Started without a model: a router. */
  router: boolean;
  wantsKey: boolean;
  /** The owner's provider that has its address. */
  provider: { id: string; name: string; enabled: boolean } | null;
  text: string;
}

/** `llama-server` as this machine has it (local-models.md section 13). */
export interface LlamaServer {
  /** KAgent has a program of its own to start. */
  installed: boolean;
  /** `installed`, or a server of the owner's runs and listens (both absent in an older daemon's answer). */
  available?: boolean;
  yours?: OwnServer | null;
  path: string | null;
  options: string[];
  /** Options this version lacks. */
  missing: string[];
  /** What to install when it is not there, or why the one found is not used (then `path` names it). */
  hint: string | null;
  /** The llama.cpp router KAgent runs with it (absent in an older daemon's answer). */
  router?: RouterView;
}

/** The owner's own Strata server (local-models.md section 13H). */
export interface StrataServer {
  installed: boolean;
  version: string | null;
  state: "running" | "noPort" | "stopped" | "notInstalled";
  url: string | null;
  wantsKey: boolean;
  provider: { id: string; name: string; enabled: boolean } | null;
  text: string;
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
  runtimes?: { llamaServer: LlamaServer; strata?: StrataServer };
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

/** The provider for the owner's own server: the router's template, or a plain OpenAI-style one for a server with one model. */
export function ownServerProvider(s: OwnServer): NewProvider | null {
  if (s.state !== "running" || !s.url || s.wantsKey || s.provider) return null;
  const name = `llama.cpp (${new URL(s.url).host})`;
  return s.router ? { templateId: "llama-router", name, baseUrl: s.url } : { templateId: "custom", name, baseUrl: s.url, apiType: "openai-chat-completions" };
}

/** The provider for a Strata server that runs and wants no key. */
export function strataProvider(s: StrataServer): NewProvider | null {
  return s.state === "running" && s.url && !s.wantsKey && !s.provider ? { templateId: "strata", baseUrl: s.url } : null;
}

export const localModelsApi = {
  /** The owner's click on Use this server: the provider is added, then its model list is read (the first request the server gets). */
  useOwnServer: async (request: NewProvider) => {
    const p = await api.post<{ id: string }>("/api/providers", request);
    await api.post(`/api/providers/${encodeURIComponent(p.id)}/fetch-models`).catch((e: unknown) => {
      throw new Error(`the provider is in Settings, Models, but its model list could not be read (${e instanceof Error ? e.message : String(e)}). Press Fetch models there to try again`);
    });
  },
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
