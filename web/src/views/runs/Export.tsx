// Export of a run (workflows.md section 33): the owner's click writes one archive on this machine (the run's records and prompts, what
// looks like a secret removed) and the card says where.
import { useState } from "react";
import { errorMessage, runsApi, type Exported, type Run } from "./api";

export function ExportCard({ run, onError }: { run: Run; onError: (m: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Exported | null>(null);
  const write = () => {
    if (busy) return;
    setBusy(true);
    setDone(null);
    runsApi.exportRun(run.id).then(
      (r) => {
        onError("");
        setDone(r);
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <div className="rn-pins" data-testid="run-export">
      <h3>Export</h3>
      <p className="rn-none">One archive with the run's record, plan, messages, each attempt and each worker's prompt. No source code and no diffs.</p>
      {/* Not `rn-actions`: those are the run's own controls (Continue, Stop, Pause). */}
      <div className="rn-export-row">
        <button type="button" disabled={busy} onClick={write} data-testid="run-export-button">Export this run</button>
      </div>
      {done && (
        <p role="status" data-testid="run-export-done">
          Written to <code>{done.path}</code> ({done.files} files, {Math.max(1, Math.round(done.bytes / 1024))} KB). What looks like a secret was removed. Your memory, the conversation's digest, and the system text around each worker's own instructions are left out. A bare login or name inside tool output can stay. Read an export before you share it. KAgent's file tools treat the folder as its own data; a command in the shell can still read it.
        </p>
      )}
    </div>
  );
}
