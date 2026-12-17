// The pure grouping of the sidebar's list (sidebar.md section 5.3), over the sessions of the
// store. No React here: the order of the sections is what the tests read.
import type { SessionRow } from "../../settings/subagents/api";

export interface Section {
  /** A key that is stable across renders: "pinned", "machine", the folder, or the date bucket. */
  key: string;
  kind: "pinned" | "folder" | "machine" | "date";
  title: string;
  /** The folder of a "folder" section. */
  path?: string;
  /** Every session of the section, newest first, also when it is closed. */
  sessions: SessionRow[];
  closed: boolean;
  /** The ids of the sessions drawn one level in: forks whose original is in this section too (fork.md, sidebar.md "Forks"). */
  nested?: Set<string>;
}

const stamp = (s: SessionRow) => Date.parse(s.updatedAt) || 0;
const newestFirst = (sessions: SessionRow[]) => [...sessions].sort((a, b) => stamp(b) - stamp(a));

/** The last component of a folder path. */
export function folderName(path: string): string {
  const parts = path.split("/").filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** The sessions the owner put away (shell.md section 5), newest first: the "Archived" group at the foot of the list. */
export function archivedOf(sessions: SessionRow[]): SessionRow[] {
  return newestFirst(sessions.filter((s) => s.archived));
}

/**
 * The sessions of one section with each fork right after its original, indented: `rows` in the order drawn and `nested`, the
 * ids that stand one level in. A fork goes under the root original that is in the list (a fork of a fork too, so the list is one
 * level deep); a fork whose original is not in the list is an ordinary row. The forks of an original keep the order they had.
 */
export function nestForks(list: SessionRow[]): { rows: SessionRow[]; nested: Set<string> } {
  const byId = new Map(list.map((s) => [s.id, s]));
  const rootOf = (s: SessionRow): SessionRow => {
    let cur = s;
    for (let hops = 0; hops < list.length; hops++) {
      const up = cur.forkedFrom ? byId.get(cur.forkedFrom.session) : undefined;
      if (!up || up.id === s.id) break;
      cur = up;
    }
    return cur;
  };
  const under = new Map<string, SessionRow[]>();
  const nested = new Set<string>();
  for (const s of list) {
    const root = rootOf(s);
    if (root.id === s.id) continue;
    nested.add(s.id);
    under.set(root.id, [...(under.get(root.id) ?? []), s]);
  }
  const rows: SessionRow[] = [];
  for (const s of list) if (!nested.has(s.id)) rows.push(s, ...(under.get(s.id) ?? []));
  return { rows, nested };
}

const nest = (list: SessionRow[]) => {
  const { rows, nested } = nestForks(list);
  return { sessions: rows, nested };
};

/** Pinned, then a section per folder (in the order of the newest session of each), then this machine. Archived sessions are not in them. */
export function projectSections(sessions: SessionRow[], closed: string[]): Section[] {
  const all = newestFirst(sessions.filter((s) => !s.archived));
  const out: Section[] = [];
  const pinned = all.filter((s) => s.pinned);
  if (pinned.length) out.push({ key: "pinned", kind: "pinned", title: "Pinned", sessions: pinned, closed: false });
  const folders = new Map<string, SessionRow[]>();
  for (const s of all) {
    if (s.pinned || !s.project) continue;
    folders.set(s.project, [...(folders.get(s.project) ?? []), s]);
  }
  for (const [path, list] of folders) out.push({ key: path, kind: "folder", title: folderName(path), path, ...nest(list), closed: closed.includes(path) });
  const machine = all.filter((s) => !s.pinned && !s.project);
  if (machine.length) out.push({ key: "machine", kind: "machine", title: "This machine", ...nest(machine), closed: false });
  return out;
}

const DAY = 86_400_000;
const midnight = (t: number) => new Date(new Date(t).getFullYear(), new Date(t).getMonth(), new Date(t).getDate()).getTime();

/** The bucket of a session: how many calendar days (local time) before `now` it was updated. */
function bucket(updatedAt: number, now: number): { key: string; title: string } {
  const days = Math.round((midnight(now) - midnight(updatedAt)) / DAY);
  if (days <= 0) return { key: "today", title: "Today" };
  if (days === 1) return { key: "yesterday", title: "Yesterday" };
  if (days <= 7) return { key: "week", title: "Previous 7 days" };
  if (days <= 30) return { key: "month", title: "Previous 30 days" };
  return { key: "older", title: "Older" };
}

/** Every session, newest first, under a heading wherever the bucket changes. */
export function recentSections(sessions: SessionRow[], now: number): Section[] {
  const out: Section[] = [];
  for (const s of newestFirst(sessions.filter((x) => !x.archived))) {
    const b = bucket(stamp(s), now);
    const last = out[out.length - 1];
    if (last && last.key === b.key) last.sessions.push(s);
    else out.push({ key: b.key, kind: "date", title: b.title, sessions: [s], closed: false });
  }
  return out;
}

/** The sessions whose title or folder contains `query` (either case), newest first; archived ones only when `archived` (the filter of the search). */
export function searchSessions(sessions: SessionRow[], query: string, archived = false): SessionRow[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  return newestFirst(archived ? sessions : sessions.filter((s) => !s.archived)).filter((s) => (s.title || "New session").toLowerCase().includes(q) || (s.project ?? "").toLowerCase().includes(q));
}

/** The ids of the rows a list draws, top to bottom: the search's result, or the rows of the open sections and then the Archived group when it is open. */
export function visibleOrder(searching: boolean, found: SessionRow[], sections: Section[], away: SessionRow[], archiveOpen: boolean): string[] {
  if (searching) return found.map((s) => s.id);
  return [...sections.filter((x) => !x.closed).flatMap((x) => x.sessions), ...(archiveOpen ? away : [])].map((s) => s.id);
}

/** The folders a conversation can be moved to: the projects the daemon knows and the folders conversations already use, by name. */
export function knownProjects(projects: { path: string; name: string }[] | undefined | null, sessions: SessionRow[]): [string, string][] {
  const known = new Map<string, string>();
  for (const p of projects ?? []) known.set(p.path, p.name);
  for (const x of sessions) if (x.project && !known.has(x.project)) known.set(x.project, folderName(x.project));
  return [...known].sort((a, b) => a[1].localeCompare(b[1]));
}
