// Several conversations at once (shell.md section 5.1): the single actions, once per selected row, with the rows that cannot be done named in
// one notice. Nothing here is a new call: Move is `PUT /api/sessions/:id/project`, Archive `PUT .../archive`, Delete the undo of `convo.ts`.
import { putArchive } from "../../sessionApi";
import { applyMeta, getStore } from "../../store";
import { notify } from "../toasts";
import { deleteManyWithUndo } from "./convo";
import { drop, selectedIds } from "./selection";
import { folderName } from "./sections";
import { setProject } from "./store";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const find = (id: string) => getStore().sessions.find((s) => s.id === id);
const title = (id: string) => find(id)?.title || "New session";

/** Why a conversation must not be touched now, or null: a turn is running, or one waits for the owner's approval. */
function busy(id: string): string | null {
  const s = getStore();
  if (s.running.has(id)) return "running";
  if (s.approvals.some((a) => a.sessionId === id)) return "waiting for an approval";
  return null;
}

type Skipped = [id: string, why: string][];

const named = (skipped: Skipped) => skipped.map(([id, why]) => `"${title(id)}" (${why})`).join(", ");

/** "Archived 3. Skipped 2: "A" (running), "B" (waiting for an approval)." */
export function summary(head: string, skipped: Skipped): string {
  return skipped.length === 0 ? head : `${head} Skipped ${skipped.length}: ${named(skipped)}.`;
}

function report(done: string[], head: string, none: string, skipped: Skipped) {
  drop(done);
  notify(summary(done.length ? head : none, skipped), skipped.length ? "error" : "info");
}

/** Move the rows to a folder, or to none (`null`). An archived row and one that is already there are skipped, as in the row's menu. */
export async function moveSelected(path: string | null, ids: string[] = selectedIds()) {
  const done: string[] = [];
  const skipped: Skipped = [];
  for (const id of ids) {
    const row = find(id);
    if (!row) continue;
    if (row.archived) skipped.push([id, "archived"]);
    else if ((row.project ?? null) === path) skipped.push([id, "already there"]);
    else {
      try {
        applyMeta(id, await setProject(id, path));
        done.push(id);
      } catch (e) {
        skipped.push([id, reason(e)]);
      }
    }
  }
  report(done, path ? `Moved ${done.length} to ${folderName(path)}.` : `Moved ${done.length} out of their project.`, "Nothing moved.", skipped);
}

/** Put the rows away, or bring them back (`archived` false). A running one, or one waiting for an approval, is skipped (the daemon refuses it too). */
export async function archiveSelected(archived: boolean, ids: string[] = selectedIds()) {
  const done: string[] = [];
  const skipped: Skipped = [];
  for (const id of ids) {
    const row = find(id);
    if (!row) continue;
    const why = archived ? busy(id) : null;
    if (why) skipped.push([id, why]);
    else if (!!row.archived === archived) skipped.push([id, archived ? "already archived" : "not archived"]);
    else {
      try {
        applyMeta(id, await putArchive(id, archived));
        done.push(id);
      } catch (e) {
        skipped.push([id, reason(e)]);
      }
    }
  }
  report(done, `${archived ? "Archived" : "Restored"} ${done.length}.`, `Nothing ${archived ? "archived" : "restored"}.`, skipped);
}

/** Delete the rows with one undo. A running one, or one waiting for an approval, is never touched: the notice says so. */
export function deleteSelected(ids: string[] = selectedIds()) {
  const skipped: Skipped = [];
  const ok: string[] = [];
  for (const id of ids) {
    const why = busy(id);
    if (why) skipped.push([id, why]);
    else if (find(id)) ok.push(id);
  }
  const gone = deleteManyWithUndo(ok);
  drop(gone);
  // The Undo toast is the confirmation of what went; only the skipped rows need a word of their own.
  if (skipped.length) notify(summary(gone.length ? "" : "Nothing deleted.", skipped).trim(), "error");
}
