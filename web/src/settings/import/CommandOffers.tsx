// The commands step of the guide (import.md section 9): Claude Code's commands as skills. Read on the owner's press only. Everything on
// the card is text of another agent's file: nothing is run, nothing referenced is read, tool permissions of the file grant nothing.
import { useState } from "react";
import { Badge, GroupCard } from "../ui";
import { importApi, type CommandOffer, type CommandResult, type CommandScan } from "./api";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

const ARGS: Record<CommandOffer["args"], string> = {
  none: "",
  mapped: "$ARGUMENTS becomes \"the request that follows /name\": type the request after the name.",
  positional: "$1, $2 ... are not supported: they stay as text.",
};

function Card({ c, picked, onPick }: { c: CommandOffer; picked: boolean; onPick: (on: boolean) => void }) {
  return (
    <div className="imp-offer" data-command-offer={c.key} data-exists={c.exists}>
      <label className="imp-tick">
        <input type="checkbox" checked={picked} disabled={c.exists} aria-label={`Import ${c.name}`} onChange={(e) => onPick(e.target.checked)} />
        <span>
          <strong>/{c.name}</strong> {c.exists && <Badge tone="warn">name exists</Badge>}
        </span>
      </label>
      <span className="hint">{c.where}</span>
      {c.description && <p className="hint">{c.description}</p>}
      {ARGS[c.args] && <p className="hint">{ARGS[c.args]}</p>}
      {c.runs.length > 0 && (
        <div data-runs>
          <p className="hint">Lines that run a command in the file. They are text here: they will not be run.</p>
          {c.runs.map((r, i) => (
            <code className="mcp-cmd" key={i}>
              {r}
            </code>
          ))}
        </div>
      )}
      {c.refs.length > 0 && (
        <div data-refs>
          <p className="hint">File references in the file. They are text here: the files are not read.</p>
          {c.refs.map((r, i) => (
            <code className="mcp-cmd" key={i}>
              {r}
            </code>
          ))}
        </div>
      )}
      {c.ignored.length > 0 && (
        <div data-ignored>
          <p className="hint">Settings of the file KAgent does not use. They give the skill no permission:</p>
          {c.ignored.map((g) => (
            <code className="mcp-cmd" key={g.key}>
              {g.key}: {g.value}
            </code>
          ))}
        </div>
      )}
    </div>
  );
}

export default function CommandOffers() {
  const [scan, setScan] = useState<CommandScan | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [result, setResult] = useState<CommandResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    setError("");
    try {
      setScan(await importApi.commands());
      setPicked([]);
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const run = async () => {
    setBusy(true);
    setError("");
    try {
      setResult(await importApi.commandsImport(picked));
      setScan(await importApi.commands());
      setPicked([]);
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <GroupCard title="Commands of Claude Code" description="A command becomes a skill that is off until you switch it on in Settings, Skills. Nothing is read until you press the button, and a command in the file is never run.">
      <div className="imp-actions" style={{ marginTop: 0 }}>
        <button type="button" disabled={busy} onClick={() => void look()}>
          {scan ? "Look again" : "Look for commands"}
        </button>
      </div>
      {error && (
        <p className="imp-error" role="alert">
          {error}
        </p>
      )}
      {result && (
        <p className="hint" role="status" data-imported={result.imported.join(",")}>
          {result.imported.length > 0 ? <Badge tone="ok">imported</Badge> : null} {result.imported.length} imported, off until you switch them on.
          {result.skipped.map((s) => ` ${s.name}: ${s.reason}.`).join("")}
        </p>
      )}
      {scan?.files.filter((f) => f.error).map((f) => (
        <p className="imp-error" key={f.path}>
          {f.path} {f.error}
        </p>
      ))}
      {scan && scan.commands.length === 0 && <p className="hint">No command was found.</p>}
      {scan?.commands.map((c) => (
        <Card key={c.key} c={c} picked={picked.includes(c.key)} onPick={(on) => setPicked(on ? [...picked, c.key] : picked.filter((k) => k !== c.key))} />
      ))}
      {scan && scan.commands.length > 0 && (
        <div className="imp-actions">
          <button className="primary" type="button" disabled={busy || picked.length === 0} onClick={() => void run()}>
            Import {picked.length} as skills (off)
          </button>
        </div>
      )}
    </GroupCard>
  );
}
