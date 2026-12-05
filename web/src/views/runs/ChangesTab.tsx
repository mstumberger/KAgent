// The Changes tab of a task (workflows.md section 8): the diff of the files its worker changed, in the diff view.
import { useEffect, useState } from "react";
import DiffView from "../../components/diff/DiffView";
import type { Diff } from "../../components/diff/model";
import type { ReviewConfig } from "../../components/diff/review";
import { errorMessage, runsApi, type Run } from "./api";

/** What the owner's comments did (diff.md section 9). */
function said(r: { via: "steering" | "mailbox"; state: string; comments: number }): string {
  const n = `${r.comments} ${r.comments === 1 ? "comment" : "comments"}`;
  return r.via === "steering" ? `Sent ${n} to the worker now.` : `Sent ${n}: they wait until the worker runs again.`;
}

export default function ChangesTab({ runId, task, stamp, state, onChanged }: { runId: string; task: string; stamp: string; state?: string; onChanged?: (r: Run) => void }) {
  const [diff, setDiff] = useState<Diff | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [error, setError] = useState("");
  useEffect(() => {
    let live = true;
    runsApi.diff(runId, task).then(
      (r) => {
        if (!live) return;
        setDiff(r.diff);
        setFiles(r.files);
        setError("");
      },
      (e) => {
        if (!live) return;
        setDiff(null);
        setError(errorMessage(e));
      },
    );
    return () => {
      live = false;
    };
  }, [runId, task, stamp]);
  const review: ReviewConfig = {
    approveOff: state === "needs_owner" ? "" : `The task is ${(state ?? "not known").replace("_", " ")}: nothing waits for your approval.`,
    send: (comments) => runsApi.comment(runId, task, comments).then(said, (e) => Promise.reject(new Error(errorMessage(e)))),
    approve: () => runsApi.decide(runId, task, "accept").then((r) => onChanged?.(r), (e) => Promise.reject(new Error(errorMessage(e)))),
  };
  return (
    <div className="rn-changes">
      {error && <div className="rn-error" role="alert">{error}</div>}
      {diff && diff.files.length === 0 && <p className="rn-none">No changes in {files.length > 0 ? files.join(", ") : "the files of this task"} against the last commit.</p>}
      {diff && diff.files.length > 0 && <DiffView diff={diff} label={`Changes of ${task}`} review={review} />}
    </div>
  );
}
