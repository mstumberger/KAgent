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
}

export interface LibraryView {
  dir: ModelsDir;
  added: string[];
  files: LibraryFile[];
}

export const libraryApi = {
  view: (offload = false) => api.get<LibraryView>(offload ? "/api/local-models/library?offload=1" : "/api/local-models/library"),
  add: (path: string) => api.post<{ path: string; found: number }>("/api/local-models/library/add", { path }),
  forget: (path: string) => api.del<void>("/api/local-models/library/add", { path }),
};
