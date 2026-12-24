// The instruction files step (import.md section 10): CLAUDE.md, AGENTS.md and Copilot's instructions as memories that wait for review. Read on
// the owner's press only. Every word of a file is untrusted text: it is shown as TEXT in a block (never markup, so an image link loads nothing),
// nothing in it is followed or run, and an imported file is given to no model before the owner accepts it on the Memory page.
import { useState } from "react";
import { Badge, GroupCard } from "../ui";
import { importApi, size, type InstructionFile, type InstructionResult, type InstructionScan } from "./api";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** The most files one press of the button imports (the daemon refuses more). */
const MAX_CHOSEN = 20;

const STATE: Record<InstructionFile["state"], string> = { new: "new", same: "imported", changed: "changed since imported" };

function Card({ f, picked, canPick, onPick }: { f: InstructionFile; picked: boolean; canPick: boolean; onPick: (on: boolean) => void }) {
  const disabled = !f.importable || (!picked && !canPick);
  return (
    <div className="imp-offer" data-instruction-offer={f.key} data-state={f.state}>
      <label className="imp-tick">
        <input type="checkbox" checked={picked} disabled={disabled} aria-label={`Import ${f.path}`} onChange={(e) => onPick(e.target.checked)} />
        <span>
          <strong>{f.agent}</strong> <code>{f.path}</code>{" "}
          {f.state !== "new" && <Badge tone={f.state === "same" ? "ok" : "warn"}>{STATE[f.state]}</Badge>}
          {f.refusal && <Badge tone="warn">cannot be imported</Badge>}
        </span>
      </label>
      <span className="hint">
        {f.project ? `Project ${f.project}` : "All projects"}, {size(f.size)}
        {f.lines !== undefined ? `, ${f.lines} ${f.lines === 1 ? "line" : "lines"}` : ""}
      </span>
      {f.importedAs && (
        <p className="hint" data-imported-as>
          Imported on {f.importedAs.on} as {f.importedAs.name}.
        </p>
      )}
      {f.refusal && (
        <p className="imp-error" data-refusal>
          {f.refusal}
        </p>
      )}
      {f.preview && f.preview.length > 0 && (
        <div>
          <p className="hint">The first lines, as they would be kept (shown as text):</p>
          <pre className="imp-preview" data-preview>
            {f.preview.join("\n")}
          </pre>
        </div>
      )}
      {f.appliesTo && <p className="hint">Applies to: {f.appliesTo}</p>}
      {!!f.cut && <p className="hint">{f.cut} characters will not be imported: the memory keeps at most 4000.</p>}
      {(!!f.secrets || !!f.hidden) && (
        <p className="hint" data-masked>
          {f.secrets ? `${f.secrets} secret${f.secrets === 1 ? "" : "s"} masked. ` : ""}
          {f.hidden ? `${f.hidden} hidden character${f.hidden === 1 ? "" : "s"} made visible.` : ""}
        </p>
      )}
      {f.refs && f.refs.length > 0 && (
        <div data-refs>
          <p className="hint">Lines with @ name other files. They are text here: the files are not read.</p>
          {f.refs.map((r, i) => (
            <code className="mcp-cmd" key={i}>
              {r}
            </code>
          ))}
        </div>
      )}
      {f.ignored && f.ignored.length > 0 && (
        <div data-ignored>
          <p className="hint">Settings of the file KAgent does not use. They change nothing here:</p>
          {f.ignored.map((g, i) => (
            <code className="mcp-cmd" key={i}>
              {g.key}: {g.value}
            </code>
          ))}
        </div>
      )}
    </div>
  );
}

export default function InstructionOffers() {
  const [scan, setScan] = useState<InstructionScan | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [result, setResult] = useState<InstructionResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    setError("");
    try {
      setScan(await importApi.instructions());
      setPicked([]);
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const run = async () => {
    if (!scan) return;
    setBusy(true);
    setError("");
    try {
      const files = scan.files.filter((f) => picked.includes(f.key)).map((f) => ({ key: f.key, hash: f.hash }));
      const done = await importApi.instructionsImport(files);
      try {
        // The result is shown with the refreshed list, never before it: a file that was just imported must not still look importable.
        setScan(await importApi.instructions());
        setPicked([]);
      } finally {
        setResult(done);
      }
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <GroupCard
      title="Instruction files of other agents"
      description="CLAUDE.md, AGENTS.md and the instruction files of Copilot, of your projects and of Claude Code and Codex. Nothing is read until you press the button."
    >
      <p className="hint" data-instruction-note>
        Nothing in these files is followed. Each one you import waits in Settings, Memory until you accept it; until then no model is given it.
      </p>
      <div className="imp-actions" style={{ marginTop: 0 }}>
        <button type="button" disabled={busy} onClick={() => void look()}>
          {scan ? "Look again" : "Look for instruction files"}
        </button>
      </div>
      {error && (
        <p className="imp-error" role="alert">
          {error}
        </p>
      )}
      {result && (
        <p className="hint" role="status" data-imported={result.imported.map((r) => r.name).join(",")}>
          {result.imported.length > 0 ? <Badge tone="ok">imported</Badge> : null} {result.imported.length} imported, waiting for your review in Settings, Memory.
          {result.skipped.map((s) => ` ${s.path}: ${s.reason}.`).join("")}
        </p>
      )}
      {scan?.notes.map((n, i) => (
        <p className="imp-error" key={i} data-note>
          {n.path} {n.reason}
        </p>
      ))}
      {scan && scan.files.length === 0 && <p className="hint">No instruction file was found.</p>}
      {scan && scan.waiting > 0 && (
        <p className="hint" data-waiting>
          {scan.waiting} imported {scan.waiting === 1 ? "file waits" : "files wait"} for your review (at most {scan.maxWaiting}).
        </p>
      )}
      {scan?.files.map((f) => (
        <Card key={f.key} f={f} picked={picked.includes(f.key)} canPick={picked.length < MAX_CHOSEN} onPick={(on) => setPicked(on ? [...picked, f.key] : picked.filter((k) => k !== f.key))} />
      ))}
      {scan && scan.files.length > 0 && (
        <div className="imp-actions">
          <button className="primary" type="button" disabled={busy || picked.length === 0} onClick={() => void run()}>
            Import chosen ({picked.length})
          </button>
        </div>
      )}
    </GroupCard>
  );
}
