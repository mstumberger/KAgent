// The duplicate model files search as /api/disk/model-dupes gives it (docs/specs/models-folder.md section 7). Data only.
export interface DupName {
  path: string;
  own: boolean;
}
export interface DupCopy {
  names: DupName[];
}
export interface DupGroup {
  sizeBytes: number;
  sha256: string;
  copies: DupCopy[];
  wastedBytes: number;
}
export interface DupLinked {
  sizeBytes: number;
  names: DupName[];
}
export interface DupReport {
  groups: DupGroup[];
  linked: DupLinked[];
  skipped: { path: string; reason: string }[];
  notes: string[];
  wastedBytes: number;
  files: number;
  cancelled: boolean;
}
export interface DupStatus {
  phase: "idle" | "running" | "done" | "failed";
  totalBytes: number;
  doneBytes: number;
  filesTotal: number;
  filesDone: number;
  current: string;
  error: string | null;
  result: DupReport | null;
}
