// Moving an Ollama install to llama.cpp (local-models.md section 13D): Preview reads Ollama's folder and lists what would happen;
// Apply links the files into the library, has the router load each, and only then moves the references; Undo puts back what it changed and says what it left.
// Started only by the owner's click here: no tool, setting or agent can start it.
import { useEffect, useState } from "react";
import { events } from "../../events";
import { Badge, Confirm, GroupCard, Toggle } from "../ui";
import { size } from "./api";
import { migrateApi, type MigratePreview, type MigrateRun, type RunState } from "./migrate-api";

const ACTION: Record<string, string> = { link: "Link", copyIfAllowed: "Copy if allowed", alreadyInLibrary: "Already in the library", alreadyMigrated: "Already moved", skip: "Stays on Ollama" };
const STATE: Record<RunState, string> = { running: "Running", filesOnly: "Files ready", waiting: "Waiting for the router", done: "Done", failed: "Failed", cancelled: "Cancelled", interrupted: "Interrupted", undoing: "Undoing", undone: "Undone" };
const CONTINUES: RunState[] = ["interrupted", "cancelled", "filesOnly", "waiting", "failed"];

/** What an undo row is about, as text (a file path, a setting, or the project rules it touched). */
function whatText(w: unknown): string {
  if (typeof w === "string") return w;
  try {
    return JSON.stringify(w) ?? "";
  } catch {
    return "";
  }
}

/** What Apply will change, said in words from the preview (store text only as text). */
function applyBody(p: MigratePreview, copy: boolean): string {
  const moving = p.models.filter((m) => m.action !== "skip");
  const copies = moving.filter((m) => m.action === "copyIfAllowed").length;
  const rewrites = p.refs.filter((r) => r.new).length;
  const off = p.providers.filter((x) => x.disableAfter).map((x) => x.name);
  const parts = [
    `${moving.length} model${moving.length === 1 ? "" : "s"} (${moving.map((m) => m.name).join(", ")}) get a file in the library: a hard link to Ollama's file${copies > 0 ? `, or a copy for ${copies} of them when a link is not possible${copy ? "" : " (not ticked: they stay on Ollama)"}` : ""}.`,
    `${rewrites} reference${rewrites === 1 ? "" : "s"} in your settings, profiles and workflows change to the llama.cpp model, only after the router loaded each file.`,
  ];
  if (p.projectRules.length > 0) parts.push(`${p.projectRules.length} project rule${p.projectRules.length === 1 ? "" : "s"} also allow the router.`);
  parts.push(off.length > 0 ? `${off.join(", ")} is turned off (not deleted).` : "Nothing is turned off.");
  parts.push("Ollama's folder is not changed. Your settings are backed up first, and Undo is on the card.");
  return parts.join(" ");
}

function why(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function PreviewView({ p }: { p: MigratePreview }) {
  const moving = p.models.filter((m) => m.action !== "skip");
  return (
    <div className="lm-migrate-preview" data-plan={p.planId}>
      {p.ollamaFolder && (
        <p className="hint">
          Ollama's folder: <code>{p.ollamaFolder}</code>
          {p.ollamaRunning ? "" : " (Ollama does not answer: the files on disk are read)"}. It is read only: nothing in it is written, renamed or deleted.
        </p>
      )}
      {p.models.length > 0 && (
        <table className="lm-migrate-table" aria-label="Models">
          <thead>
            <tr>
              <th>Model</th>
              <th>What happens</th>
              <th>Size</th>
            </tr>
          </thead>
          <tbody>
            {p.models.map((m) => (
              <tr key={m.name} data-model={m.name} data-action={m.action}>
                <td>
                  <code>{m.name}</code> <span className="hint">{m.kind}</span>
                  {m.presetId && <div className="hint">router id {m.presetId}</div>}
                </td>
                <td>
                  <Badge tone={m.action === "skip" ? "neutral" : "ok"}>{ACTION[m.action] ?? m.action}</Badge>
                  {m.reason && <div className="hint">{m.reason}</div>}
                </td>
                <td>{size(m.sizeMb)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {p.refs.length > 0 && (
        <>
          <h4>References</h4>
          <ul className="lm-migrate-refs" aria-label="References">
            {p.refs.map((r) => (
              <li key={r.at} data-at={r.at}>
                <code>{r.at}</code>: <code>{r.old}</code> {r.new ? <>to <code>{r.new}</code></> : <>stays</>} <span className="hint">({r.why})</span>
              </li>
            ))}
          </ul>
        </>
      )}
      {p.projectRules.length > 0 && (
        <p className="hint">
          Project rules that allow Ollama also get <code>{p.projectRules[0].add}</code>: {p.projectRules.map((r) => r.folder).join(", ")}.
        </p>
      )}
      {p.providers.map((pr) => (
        <p key={pr.id} className="hint" data-provider={pr.id}>
          {pr.disableAfter ? `${pr.name} is turned off after the move (nothing names it then); it is not deleted.` : `${pr.name} stays on${pr.keptBy.length ? `: ${pr.keptBy.join("; ")}` : ""}.`}
        </p>
      ))}
      {p.ownerValues.length > 0 && (
        <p className="hint" data-owner-values>
          Your values on the Ollama rows are not carried over: {p.ownerValues.map((o) => `${o.ref} (${Object.keys(o.values).join(", ")})`).join("; ")}.
        </p>
      )}
      <p className="hint">
        A vision model whose projector is merged into its file moves as a chat model without vision. Old-format files and merged projectors may load only in Ollama's own
        server: every reference moves only after the router loaded the file. Embedding models stay on Ollama.
      </p>
      {p.notes.length > 0 && (
        <ul className="hint lm-migrate-notes">
          {p.notes.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      )}
      {moving.length === 0 && p.folderFound && <p className="hint">Nothing to move.</p>}
    </div>
  );
}

function RunView({ run, busy, act }: { run: MigrateRun; busy: boolean; act: (label: string, f: () => Promise<unknown>) => void }) {
  const [deleteLast, setDeleteLast] = useState(false);
  const [confirmUndo, setConfirmUndo] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const active = run.state === "running" || run.state === "undoing";
  const undoAttempt = run.attempt === "undo";
  // Continue repeats the apply: never after an undo (that one is Undo again). Cancel only where it does something: the apply, not the undo.
  const canContinue = CONTINUES.includes(run.state) && !undoAttempt;
  const undoLabel = undoAttempt && (run.state === "failed" || run.state === "interrupted") ? "Undo again" : "Undo";
  const pct = run.progress && run.progress.totalBytes > 0 ? Math.round((run.progress.doneBytes / run.progress.totalBytes) * 100) : null;
  const r = run.report;
  return (
    <div className="lm-migrate-run" data-run={run.id} data-state={run.state}>
      <p>
        <Badge tone={run.state === "done" || run.state === "undone" ? "ok" : run.state === "failed" || run.state === "interrupted" ? "warn" : "neutral"}>{STATE[run.state]}</Badge> <span className="hint">{run.id}, step {run.step}</span>
      </p>
      {run.error && <p className="hint lm-migrate-error">{run.error}</p>}
      {run.progress && pct !== null && (
        <div className="lm-progress" role="progressbar" aria-label={`Files of ${run.progress.model}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
          <span style={{ width: `${pct}%` }} />
        </div>
      )}
      {r && (
        <ul className="lm-migrate-report" aria-label="Report">
          {r.models.filter((m) => m.result !== "skipped").map((m) => (
            <li key={m.name} data-result={m.result}>
              <code>{m.name}</code>: {m.result}
              {m.how ? ` (${m.how})` : ""}
              {m.reason ? <span className="hint"> {m.reason}</span> : null}
            </li>
          ))}
          {r.refs.map((x) => (
            <li key={x.at} data-ref={x.at} data-result={x.result}>
              <code>{x.at}</code>: {x.result}
              {x.new && x.result === "rewritten" ? <> to <code>{x.new}</code></> : <span className="hint"> {x.why}</span>}
            </li>
          ))}
        </ul>
      )}
      {r && r.undo && r.undo.length > 0 && (
        <ul className="lm-migrate-undo" aria-label="Undo report">
          {r.undo.map((u, i) => (
            <li key={i} data-kind={u.kind} data-result={u.result}>
              <code>{whatText(u.what)}</code>: {u.result === "undone" ? "put back" : "left"}
              {u.why ? <span className="hint"> {u.why}</span> : null}
            </li>
          ))}
        </ul>
      )}
      {r && r.restore.length > 0 && run.backup.present && (
        <details>
          <summary>Restore the backup by hand</summary>
          <pre>{r.restore.join("\n")}</pre>
        </details>
      )}
      <div className="lm-migrate-buttons">
        {run.state === "running" && (
          <button type="button" disabled={busy} onClick={() => act("Cancel", () => migrateApi.cancel(run.id))}>
            Cancel
          </button>
        )}
        {canContinue && (
          <button type="button" disabled={busy} onClick={() => act("Continue", () => migrateApi.resume(run.id))}>
            Continue
          </button>
        )}
        {!active && run.state !== "undone" && run.newest && (
          <button type="button" disabled={busy} onClick={() => setConfirmUndo(true)}>
            {undoLabel}
          </button>
        )}
        {!active && run.backup.present && (
          <button type="button" disabled={busy} onClick={() => setConfirmDelete(true)}>
            Delete the backup
          </button>
        )}
      </div>
      {!active && run.state !== "undone" && run.newest && (
        <Toggle checked={deleteLast} onChange={setDeleteLast} label="Undo also deletes a file whose Ollama copy is gone (the last copy)" />
      )}
      {confirmDelete && (
        <Confirm
          title="Delete the backup?"
          body="The backup holds your settings, providers (they may hold keys) and the profiles and workflows as they were before the move. After this the commands that restore them by hand no longer work. Undo of the move still works."
          confirmLabel="Delete the backup"
          danger
          onConfirm={() => {
            setConfirmDelete(false);
            act("Delete the backup", () => migrateApi.deleteBackup(run.id));
          }}
          onCancel={() => setConfirmDelete(false)}
        />
      )}
      {confirmUndo && (
        <Confirm
          title="Undo this move?"
          body={`The references, project rules and the Ollama provider go back to what they were, where nothing changed them since. The files the move made are removed${deleteLast ? ", the last copies too" : "; a file whose Ollama copy is gone stays"}. The backup stays.`}
          confirmLabel={undoLabel}
          danger={deleteLast}
          onConfirm={() => {
            setConfirmUndo(false);
            act("Undo", () => migrateApi.undo(run.id, deleteLast));
          }}
          onCancel={() => setConfirmUndo(false)}
        />
      )}
    </div>
  );
}

export default function MigrateOllama() {
  const [folder, setFolder] = useState("");
  const [preview, setPreview] = useState<MigratePreview | null>(null);
  const [run, setRun] = useState<MigrateRun | null>(null);
  const [copy, setCopy] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmApply, setConfirmApply] = useState(false);

  useEffect(() => {
    let open = true;
    migrateApi
      .runs()
      .then((r) => {
        if (open) setRun(r.runs[0] ?? null);
      })
      .catch(() => {});
    const off = events.on((ev) => {
      if (ev.type === "ollamaMigrationChanged") setRun(ev.run);
    });
    return () => {
      open = false;
      off();
    };
  }, []);

  const act = (label: string, f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    f()
      .then(() => migrateApi.runs().then((r) => setRun(r.runs[0] ?? null)))
      .catch((e) => setError(`${label}: ${why(e)}`))
      .finally(() => setBusy(false));
  };

  const look = () => {
    setBusy(true);
    setError(null);
    migrateApi
      .preview(folder.trim() || undefined)
      .then(setPreview)
      .catch((e) => setError(`Preview: ${why(e)}`))
      .finally(() => setBusy(false));
  };

  const running = run?.state === "running" || run?.state === "undoing";
  const canApply = !!preview && preview.folderFound && preview.models.some((m) => m.action !== "skip") && !running;
  const needsCopy = preview?.models.some((m) => m.action === "copyIfAllowed") ?? false;

  return (
    <GroupCard
      title="Move Ollama's models to llama.cpp"
      description="The files Ollama downloaded are linked into the library, so llama.cpp runs them without Ollama. Ollama's folder is never changed. Preview first; Undo puts back what it changed and says what it left."
    >
      <div className="lm-migrate" aria-label="Move from Ollama">
        <div className="lm-migrate-folder">
          <input type="text" placeholder="Ollama's models folder (empty: the usual places)" value={folder} onChange={(e) => setFolder(e.target.value)} aria-label="Ollama's models folder" />
          <button type="button" disabled={busy} onClick={look}>
            Preview
          </button>
        </div>
        {error && <p className="hint lm-migrate-error">{error}</p>}
        {preview && <PreviewView p={preview} />}
        {preview && needsCopy && (
          <Toggle checked={copy} onChange={setCopy} label={`Copy the files that cannot be linked (${size(preview.diskNeededMb)} needed${preview.freeMb !== null ? `, ${size(preview.freeMb)} free` : ""})`} />
        )}
        {preview && (
          <button
            type="button"
            className="primary"
            disabled={busy || !canApply}
            onClick={() => setConfirmApply(true)}
          >
            Apply
          </button>
        )}
        {preview && confirmApply && (
          <Confirm
            title="Move these models to llama.cpp?"
            body={applyBody(preview, copy)}
            confirmLabel="Apply"
            onConfirm={() => {
              setConfirmApply(false);
              act("Apply", () => migrateApi.apply(preview.planId, copy, folder.trim() || undefined).then(() => setPreview(null)));
            }}
            onCancel={() => setConfirmApply(false)}
          />
        )}
        {run && <RunView run={run} busy={busy} act={act} />}
      </div>
    </GroupCard>
  );
}
