// The checks of a definition, read-only, and the owner's approvals of check commands with Revoke (workflows.md sections 16.3 and 16.7).
import { useEffect, useState } from "react";
import { Confirm } from "../ui";
import { workflowsApi, type CheckApproval, type CheckCommand } from "./api";

/** One argument per entry, quoted when it holds a space or is empty: what will be passed, verbatim. */
export function argvText(argv: string[]): string {
  return argv.map((a) => (/^[A-Za-z0-9_./=:,+@%-]+$/.test(a) ? a : `'${a.replace(/'/g, "'\\''")}'`)).join(" ");
}

export function ChecksTable({ checks }: { checks: CheckCommand[] }) {
  if (checks.length === 0) return null;
  return (
    <div className="wf-table-wrap">
      <table className="wf-table" aria-label="Checks">
        <thead>
          <tr>
            <th>Check</th>
            <th>Command</th>
            <th>Folder</th>
            <th>Limit</th>
            <th>Kind</th>
          </tr>
        </thead>
        <tbody>
          {checks.map((c) => (
            <tr key={c.name} data-check={c.name}>
              <td>{c.name}</td>
              <td>
                <code>{argvText(c.argv)}</code>
                {(c.env ?? []).length > 0 && <div className="hint">also gets {(c.env ?? []).join(", ")}</div>}
              </td>
              <td>{c.cwd ?? "the task's"}</td>
              <td>{c.timeout ?? 600} s</td>
              <td>{c.required === false ? "informational" : "required"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Every approved command, newest first, with Revoke (a confirm). `round` reads the list again. */
export function Approvals({ round, onChanged }: { round: number; onChanged: (message: string, bad?: boolean) => void }) {
  const [rows, setRows] = useState<CheckApproval[] | null>(null);
  const [error, setError] = useState("");
  const [tick, setTick] = useState(0);
  const [revoking, setRevoking] = useState<CheckApproval | null>(null);
  useEffect(() => {
    let open = true;
    workflowsApi.approvals().then(
      (r) => {
        if (open) {
          setRows(r.approvals);
          setError("");
        }
      },
      (e: unknown) => {
        if (open) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      open = false;
    };
  }, [round, tick]);
  const revoke = () => {
    const a = revoking;
    setRevoking(null);
    if (!a) return;
    workflowsApi.revokeApproval(a.id).then(
      () => onChanged(`Revoked ${a.name} for ${a.project}`),
      (e: unknown) => onChanged(`Revoking failed: ${e instanceof Error ? e.message : String(e)}`, true),
    ).finally(() => setTick((n) => n + 1));
  };
  return (
    <section className="wf-approvals" aria-label="Approved check commands">
      <h3>Approved check commands</h3>
      <p className="hint">You approved these exact commands for these projects: KAgent runs them after each round of a run there, as each line says. A changed command, or a change of the project's sandbox, asks again; a revoked one never runs.</p>
      {error && (
        <p className="sb-error" role="alert">
          {error}
        </p>
      )}
      {rows && rows.length === 0 && <p className="hint">None yet: a run with checks asks you on its page.</p>}
      {rows && rows.length > 0 && (
        <ul className="wf-approval-list">
          {rows.map((a) => (
            <li key={a.id} data-approval={a.id}>
              <div className="wf-approval-head">
                <strong>{a.name}</strong> <span className="hint">in</span> <code>{a.project}</code>
              </div>
              <code className="wf-approval-argv">{argvText(a.argv)}</code>
              <div className="hint">
                Folder {a.cwd ?? "the task's"}, {a.timeout} s{a.env.length > 0 ? `, also gets ${a.env.join(", ")}` : ""}, approved {new Date(a.approvedAt).toLocaleString()}
              </div>
              <div className="hint wf-approval-terms" data-terms={a.terms?.mode ?? "unsandboxed"}>
                {a.legacy
                  ? "Approved before the sandbox existed: runs without a sandbox, as you"
                  : a.terms?.mode === "sandboxed"
                    ? `Runs in a sandbox ${a.terms.network ? "with" : "without"} network${(a.terms.grants ?? []).length > 0 ? `, reading ${(a.terms.grants ?? []).join(", ")}` : ""}`
                    : "Runs without a sandbox, as you"}
              </div>
              <button type="button" className="danger" aria-label={`Revoke ${a.name} for ${a.project}`} onClick={() => setRevoking(a)}>
                Revoke
              </button>
            </li>
          ))}
        </ul>
      )}
      {revoking && (
        <Confirm
          title={`Revoke ${revoking.name}?`}
          body={`The command will not run in ${revoking.project} until you approve it again. A run that is going now fails its task at the next check.`}
          confirmLabel="Revoke"
          danger
          onCancel={() => setRevoking(null)}
          onConfirm={revoke}
        />
      )}
    </section>
  );
}
