// The sandbox of the engine's checks on Settings -> Workflows (workflows.md section 23.8): the state on this machine, and per project the
// mode, the read-only folders the owner types and a network tick per approved command. Saving asks first: the project's commands then ask
// for approval again. Two ticks say what the project's workers may do (section 29.3): their commands' network, and the coders' files-only
// sandbox; they make no approval pending. What the sandbox protects and what it does not is said in plain words. Texts from the daemon
// are shown as text.
import { useEffect, useState } from "react";
import { Confirm } from "../ui";
import { workflowsApi, type CheckApproval, type ProjectSandbox, type SandboxMode, type SandboxView } from "./api";
import { argvText } from "./Checks";

interface Draft {
  mode: SandboxMode;
  grants: string;
  network: string[];
  workerNetwork: boolean;
  coderSandbox: boolean;
}

const draftOf = (p: ProjectSandbox): Draft => ({ mode: p.mode, grants: (p.grants ?? []).join("\n"), network: [...(p.network ?? [])], workerNetwork: !!p.workerNetwork, coderSandbox: !!p.coderSandbox });
const same = (a: string[], b: string[]) => [...a].sort().join("\n") === [...b].sort().join("\n");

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
    const checks = checksChange();
    workflowsApi
      .setSandbox({ project: p.project, mode: d.mode, grants, network: d.mode === "sandboxed" ? d.network : [], workerNetwork: d.workerNetwork, coderSandbox: d.coderSandbox })
      .then(
        () => {
          setError("");
          onSaved(checks ? `Saved the sandbox of ${p.project}: its check commands ask for approval again` : `Saved what the workers of ${p.project} may do`);
        },
        (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
      )
      .finally(() => setBusy(false));
  };
  // Only the mode, the folders and the ticks per command change a check's terms (section 23.5); the workers' two ticks do not.
  const checksChange = () => {
    const grants = d.grants.split("\n").map((g) => g.trim()).filter(Boolean);
    return d.mode !== p.mode || !same(grants, p.grants ?? []) || !same(d.mode === "sandboxed" ? d.network : [], p.mode === "sandboxed" ? (p.network ?? []) : []);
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
      <div className="wf-sandbox-workers">
        <span className="hint">Workers of this project:</span>
        {d.mode === "sandboxed" ? (
          <label className="ui-toggle-line">
            <input type="checkbox" aria-label={`Workers may use the network in ${p.project}`} checked={d.workerNetwork} onChange={(e) => setD((x) => ({ ...x, workerNetwork: e.target.checked }))} />
            <span>Workers may use the network (their shell commands run in the sandbox; off: no network at all)</span>
          </label>
        ) : (
          <p className="hint wf-sandbox-workers-open">
            {p.legacy ? "Its workers run unsandboxed until you set this project's sandbox. " : ""}
            Their shell commands and their other tools run unsandboxed as you, like the checks. Their file tools still write only in their worktree. A background job can swap a check's file between its hash and its start.
          </p>
        )}
        {d.mode === "sandboxed" && (
          <p className="hint wf-sandbox-network-note">With the network a worker reaches every service on this PC, a browser with an open DevTools port included, and gets web_fetch and web_search. Without it a worker has only its files, the shell in the sandbox, its notes and the run. Either way it can read your memory and your skills through its tools (with the network that can leave this PC), and its report reaches the agent that runs the workflow outside the box.</p>
        )}
        <label className="ui-toggle-line">
          <input type="checkbox" aria-label={`Coding agents in a files-only sandbox in ${p.project}`} checked={d.coderSandbox} onChange={(e) => setD((x) => ({ ...x, coderSandbox: e.target.checked }))} />
          <span>Coding agents in a files-only sandbox: they write only in the worktree and their own folder, the network stays on</span>
        </label>
        <p className="hint wf-sandbox-coder-note">Not verified with the real coding agents: if one fails to start or to log in, switch this off. Ways out of the box that remain: ~/.claude.json (it holds MCP servers and Claude Code rewrites it) and a settings, hooks or MCP file an agent creates new; a command written there runs the next time you start that agent, outside the box.</p>
      </div>
      {error && (
        <p className="sb-error" role="alert" data-error="sandbox">
          {error}
        </p>
      )}
      <button type="button" disabled={busy} aria-label={`Save the sandbox of ${p.project}`} onClick={() => (checksChange() ? setAsking(true) : save())}>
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
    <section className="wf-sandbox" aria-label="Sandbox for checks and workers">
      <h3>Sandbox for checks and workers</h3>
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
            <>Not available: {st.reason}. A project set to Sandboxed does not run its checks, nor its workers' commands, until this is fixed.</>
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
