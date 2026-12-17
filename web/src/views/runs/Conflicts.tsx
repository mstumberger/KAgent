// The merge check of a run (workflows.md section 20): which task branches would not merge cleanly, computed by git without a merge.
// Facts only: nothing here merges, resolves or reorders. File names come from the repository and are shown as text (React escapes them).
import type { ConflictPair, Conflicts } from "./api";

const short = (sha: string) => sha.slice(0, 8);

/** "T2 and T3", or "T4 and the project's main (1a2b3c4d)"; from one task's side, the other one only. */
function other(p: ConflictPair, task?: string): string {
  const b = p.bKind === "project" ? `the project's ${p.b} (${short(p.bSha)})` : p.b;
  if (!task) return `${p.a} and ${b}`;
  return p.a === task ? b : p.a;
}

/** "merge cleanly" for a pair ("T2 and T3 merge cleanly"), "merges cleanly" from one task's side ("With T3: merges cleanly"). */
function verdict(p: ConflictPair, one = false): string {
  if (p.outcome === "clean") return one ? "merges cleanly" : "merge cleanly";
  if (p.outcome === "conflicts") return `${one ? "does" : "do"} not merge cleanly: ${p.fileCount} file${p.fileCount === 1 ? "" : "s"}`;
  return `not checked: ${p.why}`;
}

function Files({ p }: { p: ConflictPair }) {
  if (p.outcome !== "conflicts" || p.files.length === 0) return null;
  const more = p.fileCount - p.files.length;
  return (
    <ul className="rn-merge-files" aria-label={`Files that conflict between ${other(p)}`}>
      {p.files.map((f, i) => (
        <li key={i}><code>{f}</code></li>
      ))}
      {more > 0 && <li className="rn-none">and {more} more</li>}
    </ul>
  );
}

/** The run's whole check, under the stack heading. */
export function MergeCheck({ conflicts }: { conflicts?: Conflicts | null }) {
  if (!conflicts || (!conflicts.note && conflicts.pairs.length === 0 && !conflicts.checkedAt)) return null;
  return (
    <div className="rn-merge" aria-label="Merge check">
      <h4>Merge check</h4>
      <p className="rn-none">Computed by git without a merge: nothing was merged, rebased or reordered. You decide.</p>
      {conflicts.note ? (
        <p className="rn-merge-note">{conflicts.note}</p>
      ) : conflicts.pairs.length === 0 ? (
        <p className="rn-none">Nothing to compare: every branch holds the others it meets, and the project did not move.</p>
      ) : (
        <ul className="rn-merge-list">
          {conflicts.pairs.map((p) => (
            <li key={`${p.a}|${p.bKind}|${p.b}`} className="rn-merge-pair" data-outcome={p.outcome} data-a={p.a} data-b={p.b}>
              <span className={`rn-merge-dot rn-merge-${p.outcome}`} aria-hidden="true" />
              {other(p)} {verdict(p)}
              <Files p={p} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** The pairs of one stack row, from that task's side; nothing when it is in none. */
export function RowConflicts({ conflicts, task }: { conflicts?: Conflicts | null; task: string }) {
  const mine = (conflicts?.pairs ?? []).filter((p) => p.a === task || (p.bKind === "task" && p.b === task));
  if (mine.length === 0) return null;
  return (
    <ul className="rn-stack-merge" data-merge={task} aria-label={`Merge check of ${task}`}>
      {mine.map((p) => (
        <li key={`${p.a}|${p.bKind}|${p.b}`} data-outcome={p.outcome}>
          <span className={`rn-merge-dot rn-merge-${p.outcome}`} aria-hidden="true" />
          With {other(p, task)}: {verdict(p, true)}
          <Files p={p} />
        </li>
      ))}
    </ul>
  );
}
