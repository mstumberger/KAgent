// The sandbox of the engine's checks on Settings -> Workflows (workflows.md section 23.8): the state on this machine, and per project the
// mode, the read-only folders the owner types and a network tick per approved command. Saving asks first: the project's commands then ask
// for approval again. What the sandbox protects and what it does not is said in plain words. Texts from the daemon are shown as text.
import { useEffect, useState } from "react";
import { Confirm } from "../ui";
import { workflowsApi, type CheckApproval, type ProjectSandbox, type SandboxMode, type SandboxView } from "./api";
import { argvText } from "./Checks";

interface Draft {
  mode: SandboxMode;
  grants: string;
  network: string[];
}

const draftOf = (p: ProjectSandbox): Draft => ({ mode: p.mode, grants: (p.grants ?? []).join("\n"), network: [...(p.network ?? [])] });

function ProjectCard({ p, commands, onSaved }: { p: ProjectSandbox; commands: CheckApproval[]; onSaved: (message: string, bad?: boolean) => void }) {
  const [d, setD] = useState<Draft>(() => draftOf(p));
  const [error, setError] = useState("");
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setD(draftOf(p));
  }, [p]);
  const save = () => {
    setAsking(false);
    setBusy(true);
    const grants = d.grants.split("\n").map((g) => g.trim()).filter(Boolean);
    workflowsApi
      .setSandbox({ project: p.project, mode: d.mode, grants, network: d.mode === "sandboxed" ? d.network : [] })
      .then(
        () => {
          setError("");
          onSaved(`Saved the sandbox of ${p.project}: its check commands ask for approval again`);
        },
        (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
      )
      .finally(() => setBusy(false));
  };
  const tick = (hash: string, on: boolean) => setD((x) => ({ ...x, network: on ? [...x.network.filter((h) => h !== hash), hash] : x.network.filter((h) => h !== hash) }));
  const name = (m: SandboxMode) => `sandbox-mode-${p.project}-${m}`;
  return (
    <li className="wf-sandbox-project" data-project={p.project}>
      <div className="wf-approval-head">
        <code>{p.project}</code>
      </div>
      {p.legacy && <p className="hint wf-sandbox-legacy">Approved before the sandbox existed: its checks run without a sandbox. Switch to Sandboxed (recommended) and approve again.</p>}
      <div className="wf-sandbox-modes" role="radiogroup" aria-label={`Sandbox mode of ${p.project}`}>
        <label className="ui-toggle-line">
          <input type="radio" id={name("sandboxed")} name={`mode-${p.project}`} checked={d.mode === "sandboxed"} onChange={() => setD((x) => ({ ...x, mode: "sandboxed" }))} /> Sandboxed (recommended)
        </label>
        <label className="ui-toggle-line">
          <input type="radio" id={name("unsandboxed")} name={`mode-${p.project}`} checked={d.mode === "unsandboxed"} onChange={() => setD((x) => ({ ...x, mode: "unsandboxed" }))} /> Not sandboxed: the checks run as you
        </label>
      </div>
      {d.mode === "sandboxed" && (
        <>
          <label className="wf-sandbox-grants">
            <span>Folders the checks may read (one per line, e.g. ~/.cargo, ~/.rustup)</span>
            <textarea rows={3} aria-label={`Read-only folders for ${p.project}`} value={d.grants} aria-invalid={error ? true : undefined} onChange={(e) => setD((x) => ({ ...x, grants: e.target.value }))} />
          </label>
          {commands.length > 0 && (
            <div className="wf-sandbox-network">
              <span className="hint">Network, per command (off: no network at all, not even this machine's):</span>
              {commands.map((c) => (
                <label key={c.id} className="ui-toggle-line">
                  <input type="checkbox" aria-label={`Network for ${c.name} in ${p.project}`} checked={!!c.hash && d.network.includes(c.hash)} disabled={!c.hash} onChange={(e) => c.hash && tick(c.hash, e.target.checked)} />
                  <span>
                    {c.name} <code>{argvText(c.argv)}</code>
                  </span>
                </label>
              ))}
            </div>
          )}
        </>
      )}
      {error && (
        <p className="sb-error" role="alert" data-error="sandbox">
          {error}
        </p>
      )}
      <button type="button" disabled={busy} aria-label={`Save the sandbox of ${p.project}`} onClick={() => setAsking(true)}>
        Save
      </button>
      {asking && (
        <Confirm
          title="Change how the checks run?"
          body={`The check commands of ${p.project} will ask for your approval again at the next run (a scheduled run will not start until then).`}
          confirmLabel="Save"
          onCancel={() => setAsking(false)}
          onConfirm={save}
        />
      )}
    </li>
  );
}

/** The Sandbox card. `round` reads it again. */
export function SandboxCard({ round, onChanged }: { round: number; onChanged: (message: string, bad?: boolean) => void }) {
  const [view, setView] = useState<SandboxView | null>(null);
  const [approvals, setApprovals] = useState<CheckApproval[]>([]);
  const [error, setError] = useState("");
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let open = true;
    Promise.all([workflowsApi.sandbox(), workflowsApi.approvals()]).then(
      ([v, a]) => {
        if (open) {
          setView(v);
          setApprovals(a.approvals ?? []);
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
  const st = view?.state;
  const projects = view?.projects ?? [];
  return (
    <section className="wf-sandbox" aria-label="Sandbox for checks">
      <h3>Sandbox for checks</h3>
      {error && (
        <p className="sb-error" role="alert">
          {error}
        </p>
      )}
      {st && (
        <p className="wf-sandbox-state" data-available={st.available ? "yes" : "no"}>
          {st.available ? (
            <>
              Available: {st.tool} {st.version}
              {st.scope ? "" : " (no memory limit: the systemd user manager is not reachable)"}
            </>
          ) : (
            <>Not available: {st.reason}. A project set to Sandboxed does not run its checks until this is fixed.</>
          )}
        </p>
      )}
      {view && (
        <>
          {view.protects && <p className="hint wf-sandbox-protects">{view.protects}</p>}
          {view.notProtected && <p className="hint wf-sandbox-not">{view.notProtected}</p>}
          {projects.length === 0 && <p className="hint">No project has check commands yet: a new project's checks run sandboxed, without network and without your folders.</p>}
          <ul className="wf-sandbox-list">
            {projects.map((p) => (
              <ProjectCard
                key={p.project}
                p={p}
                commands={(approvals ?? []).filter((a) => a.project === p.project)}
                onSaved={(m, bad) => {
                  onChanged(m, bad);
                  setTick((n) => n + 1);
                }}
              />
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
