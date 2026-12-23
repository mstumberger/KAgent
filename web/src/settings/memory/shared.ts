// Shared by the Memory page (memory.md section 7): the rules a new memory must follow
// (the daemon's, tools.md section 18, so a field says what is wrong before anything is
// sent), the filters and the order of the list.
import type { MemoryDraft, MemoryType, MemoryView } from "./client";

export const NAME_RULE = /^[a-z0-9][a-z0-9-]{0,63}$/;
export const MAX_DESCRIPTION = 1024;
export const MAX_CONTENT = 4000;
/** At most this many files, the two core files included. */
export const MAX_FILES = 200;
/** The names of the files KAgent keeps itself: no topic memory takes them. */
export const RESERVED: string[] = ["memory", "user", "machine"];

export const TYPES: MemoryType[] = ["user", "feedback", "machine", "project", "reference"];
export const TYPE_LABEL: Record<MemoryType, string> = { user: "user", feedback: "feedback", machine: "machine", project: "project", reference: "reference" };

/** What each filter shows; "Needs review" is the first order of the list. */
export type Filter = "All" | "Needs review" | "Feedback" | "User" | "Machine" | "Project" | "Reference";
export const FILTERS: Filter[] = ["All", "Needs review", "Feedback", "User", "Machine", "Project", "Reference"];

/** Today, as the daemon writes a day in a memory file: the local date. */
export function localDay(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Why a memory is out of recall (memory.md section 2), or `null` while it is recalled. */
export function state(m: Pick<MemoryView, "validUntil" | "supersededBy">, today = localDay()): "forgotten" | "replaced" | null {
  if (m.supersededBy) return "replaced";
  return m.validUntil && m.validUntil <= today ? "forgotten" : null;
}

/** Written by the agent, captured from a page or imported from another agent's file, and not yet seen by the owner: what waits for a review. */
export function needsReview(m: Pick<MemoryView, "source" | "reviewed" | "validUntil" | "supersededBy">, today = localDay()): boolean {
  return (m.source === "agent" || m.source === "capture" || m.source === "import") && !m.reviewed && state(m, today) === null;
}

/** Captured from a page with the browser extension, or imported from another agent's file, and not accepted: not a memory yet, never recalled
 * (extension.md section 7, import.md section 10). */
export function isCandidate(m: Pick<MemoryView, "source" | "reviewed">): boolean {
  return (m.source === "capture" || m.source === "import") && !m.reviewed;
}

/** The agent of an imported memory, as the owner reads it. */
export const ORIGIN_LABEL: Record<string, string> = { claude: "Claude Code", codex: "Codex", copilot: "Copilot", "agents-md": "AGENTS.md" };

export function inFilter(m: MemoryView, f: Filter): boolean {
  switch (f) {
    case "All":
      return true;
    case "Needs review":
      return needsReview(m);
    case "Feedback":
      return m.type === "feedback";
    case "User":
      return m.type === "user";
    case "Machine":
      return m.type === "machine";
    case "Project":
      return m.type === "project";
    case "Reference":
      return m.type === "reference";
  }
}

/** The order of the list (memory.md section 7): needs review first, then by updated time; what is out of recall comes last. */
export function sortMemories(list: MemoryView[]): MemoryView[] {
  const rank = (m: MemoryView) => (state(m) ? 2 : needsReview(m) ? 0 : 1);
  return [...list].sort((a, b) => rank(a) - rank(b) || b.updatedAt.localeCompare(a.updatedAt) || a.name.localeCompare(b.name));
}

/** "712 bytes", "2.4 KB", "1.1 MB". */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export type DraftErrors = Partial<Record<"name" | "description" | "content", string>>;

/** What is wrong with a memory before it is sent. The name of a memory being changed is fixed. */
export function draftErrors(d: MemoryDraft, existing: string[], editing: boolean): DraftErrors {
  const out: DraftErrors = {};
  const name = d.name.trim();
  if (!name) out.name = "A name is required.";
  else if (!NAME_RULE.test(name)) out.name = "Lowercase letters, digits and hyphens only; a letter or a digit first; at most 64 characters.";
  else if (RESERVED.includes(name)) out.name = `"${name}" is the name of a file KAgent keeps itself. Choose another name.`;
  else if (!editing && existing.includes(name)) out.name = `A memory named "${name}" exists already.`;
  if ([...d.description].length > MAX_DESCRIPTION) out.description = `At most ${MAX_DESCRIPTION} characters.`;
  const chars = [...d.content.trim()].length;
  if (!chars) out.content = "Write the fact to remember.";
  else if (chars > MAX_CONTENT) out.content = `The content is ${chars} characters; at most ${MAX_CONTENT}.`;
  return out;
}

/** The name of a memory's project: the last part of its folder (memory.md section 12.4). */
export function projectName(folder: string): string {
  return folder.replace(/\/+$/, "").split("/").pop() || folder;
}

/** The folders of the tree below the two pinned rows, in order (memory.md section 13.1); `projects/<leaf>` folders follow them. */
export const TYPE_FOLDERS = ["people", "feedback", "machine", "reference"] as const;

/** The folder a memory sits in, derived as the store derives it: its project first, then its type; a `project` memory with no project is a `reference`. */
export function folderOf(m: Pick<MemoryView, "type" | "project">): string {
  if (m.project) return `projects/${projectName(m.project)}`;
  switch (m.type) {
    case "user":
      return "people";
    case "feedback":
      return "feedback";
    case "machine":
      return "machine";
    default:
      return "reference";
  }
}

/** What a folder row of the tree shows: its key (`review`, `all`, `core`, a type folder or `projects/<leaf>`), its label and how many memories it holds. */
export interface FolderRow {
  key: string;
  label: string;
  count: number;
}

/** The tree's folders from the memories shown: Needs review and All pinned first, then the type folders and the projects' that hold something. */
export function folderRows(list: MemoryView[], core = 0): FolderRow[] {
  const by = new Map<string, number>();
  for (const m of list) by.set(folderOf(m), (by.get(folderOf(m)) ?? 0) + 1);
  const rows: FolderRow[] = [
    { key: "review", label: "Needs review", count: list.filter((m) => needsReview(m)).length },
    { key: "all", label: "All memories", count: list.length },
  ];
  if (core) rows.push({ key: "core", label: "core", count: core });
  for (const f of TYPE_FOLDERS) if (by.has(f)) rows.push({ key: f, label: f, count: by.get(f) ?? 0 });
  [...by.keys()]
    .filter((k) => k.startsWith("projects/"))
    .sort()
    .forEach((k) => rows.push({ key: k, label: k, count: by.get(k) ?? 0 }));
  return rows;
}

/** The memories a folder key shows. */
export function inFolder(m: MemoryView, key: string): boolean {
  return key === "all" ? true : key === "review" ? needsReview(m) : folderOf(m) === key;
}

/** The names a body links to with `[[name]]`, in order of appearance. */
export const LINK_RE = /\[\[([a-z0-9][a-z0-9-]{0,63})\]\]/g;
