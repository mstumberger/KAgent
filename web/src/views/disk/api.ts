// The Disk page's data as /api/disk gives it (docs/specs/health.md section 7).
export interface FileSystem {
  source: string;
  fstype: string;
  mount: string;
  size: number;
  used: number;
  avail: number;
  usedPct: number;
}
export interface Node {
  name: string;
  path: string;
  bytes: number;
  files: number;
  dir: boolean;
  children: Node[];
}
export interface Item {
  path: string;
  bytes: number;
}
export interface Usage {
  root: string;
  tree: Node;
  topDirs: Item[];
  topFiles: Item[];
  entries: number;
  unreadable: number;
  skipped: { path: string; reason: string }[];
  skippedCount: number;
  partial: boolean;
  tookMs: number;
}
export interface ScanStatus {
  phase: "idle" | "running" | "done" | "failed";
  root: string;
  entries: number;
  bytes: number;
  current: string;
  error: string | null;
  result: Usage | null;
}
export interface DiskState {
  home: string;
  filesystems: FileSystem[] | null;
  unavailable: string | null;
  scan: ScanStatus;
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** The path below the scan root: "Videos/2024" for the root "/home/me" and "/home/me/Videos/2024". */
export function rel(path: string, root: string): string {
  return path.startsWith(root + "/") ? path.slice(root.length + 1) : path === root ? "." : path;
}
