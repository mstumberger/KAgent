// The review block of an ended coder run (coders.md section 8.3), in the header of its session: the branch and the worktree it worked
// in, the commits, the changed files with their counts, and "Show the diff" (POST /api/diff, the diff view of diff.md). Every name and
// subject is the run's data: React shows it as text. Nothing here merges or pushes: taking the work over is the owner's.
import { useState } from "react";
import { api, ApiError } from "../../api";
import DiffView from "../../components/diff/DiffView";
import type { Diff } from "../../components/diff/model";
import "./coders.css";

export interface CoderReview {
  tool: string;
  profile: string;
  project: string;
  branch: string | null;
  worktree: string | null;
  base: string | null;
  edited: string[];
  commits: { sha: string; subject: string }[];
  commitCount: number;
  changed: { path: string; added: number | null; removed: number | null }[];
  changedCount: number;
  status: string;
  stat: string;
  diff: { project: string; from: string; to?: string } | null;
  dirtyProject: boolean;
  linesAdded?: number;
  linesRemoved?: number;
  removed?: boolean;
  worktreeBytes?: number | null;
  notes?: string[];
}

function counts(c: CoderReview["changed"][number]): string {
  return c.added === null || c.removed === null ? "binary" : `+${c.added} -${c.removed}`;
}

export default function RunReview({ review }: { review: CoderReview }) {
  const [diff, setDiff] = useState<Diff | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const range = review.diff;
  const show = () => {
    if (!range) return;
    setBusy(true);
    api.post<{ diff: Diff }>("/api/diff", range).then(
      (r) => {
        setDiff(r.diff);
        setError("");
        setBusy(false);
      },
      (e: unknown) => {
        setDiff(null);
        setError(e instanceof ApiError ? e.message : String(e));
        setBusy(false);
      },
    );
  };
  return (
    <section className="cd-review" aria-label="Review of the run">
      <div className="cd-review-head">
        <strong>Review</strong>
        {review.branch ? (
          <span data-fact="branch">
            branch <code>{review.branch}</code> from <code>{(review.base ?? "").slice(0, 12)}</code>
          </span>
        ) : (
          <span data-fact="branch">{range ? "in the project folder, no worktree" : "the folder is not a git repository"}</span>
        )}
        {review.worktree && (
          <span data-fact="worktree" title={review.worktree}>
            {review.worktree}
          </span>
        )}
        <span data-fact="counts">
          {review.commitCount} {review.commitCount === 1 ? "commit" : "commits"}, {review.changedCount} {review.changedCount === 1 ? "file" : "files"} changed
        </span>
        {range && (
          <button type="button" disabled={busy} onClick={() => (diff ? setDiff(null) : show())}>
            {diff ? "Hide the diff" : "Show the diff"}
          </button>
        )}
      </div>
      {review.dirtyProject && <p className="hint">The project had uncommitted changes: the run started without them.</p>}
      {review.removed && <p className="hint" data-fact="removed">The run left no change: its worktree and its branch were removed.</p>}
      {(review.notes ?? []).map((n, i) => (
        <p key={i} className="hint" data-fact="note">
          {n}
        </p>
      ))}
      {review.commits.length > 0 && (
        <ul className="cd-review-commits" aria-label="Commits of the run">
          {review.commits.map((c) => (
            <li key={c.sha}>
              <code>{c.sha.slice(0, 8)}</code> {c.subject}
            </li>
          ))}
        </ul>
      )}
      {review.changed.length > 0 && (
        <ul className="cd-review-files" aria-label="Changed files">
          {review.changed.map((c) => (
            <li key={c.path}>
              <span className="cd-review-path">{c.path}</span> <span className="cd-review-count">{counts(c)}</span>
            </li>
          ))}
        </ul>
      )}
      {review.branch && <p className="hint">Nothing was merged or pushed. Taking the work over is yours: ask for it, and it comes as a card.</p>}
      {error && (
        <p className="cd-invalid" role="alert">
          {error}
        </p>
      )}
      {diff && (
        <div className="cd-review-diff">
          <DiffView diff={diff} label="Changes of the run" />
        </div>
      )}
    </section>
  );
}
