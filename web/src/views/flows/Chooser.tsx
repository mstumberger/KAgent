// The chooser behind "+" (flow-canvas.md sections 2 and 13): the workflows, shipped first, then the flows, with a filter.
import { useEffect, useRef, useState } from "react";
import { useOverlay } from "../../router/overlays";
import { NAME_RULE, type Row } from "../../settings/workflows/api";
import type { FlowRow } from "./flowApi";

interface Props {
  rows: Row[];
  flows: FlowRow[];
  onPick: (name: string) => void;
  onClose: () => void;
  /** Make an empty own workflow of this name and open it. */
  onNew: (name: string) => Promise<void>;
  /** The same for a flow. */
  onNewFlow: (name: string) => Promise<void>;
}

export default function Chooser({ rows, flows, onPick, onClose, onNew, onNewFlow }: Props) {
  const [filter, setFilter] = useState("");
  const [naming, setNaming] = useState<string | null>(null);
  const [kind, setKind] = useState<"workflow" | "flow">("workflow");
  const [error, setError] = useState("");
  const create = (name: string) => {
    if (!NAME_RULE.test(name)) return setError("Lower case letters, digits and hyphens, at most 64, starting with a letter or a digit.");
    setError("");
    (kind === "flow" ? onNewFlow : onNew)(name).catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };
  const input = useRef<HTMLInputElement>(null);
  useOverlay(true, onClose);
  useEffect(() => {
    input.current?.focus();
  }, []);
  const q = filter.trim().toLowerCase();
  const all = [
    ...[...rows].sort((a, b) => Number(b.shipped) - Number(a.shipped) || a.name.localeCompare(b.name)).map((r) => ({ name: r.name, description: r.description, kind: r.shipped ? "Shipped" : "Yours" })),
    ...[...flows].sort((a, b) => a.name.localeCompare(b.name)).map((r) => ({ name: r.name, description: r.description, kind: "Flow" })),
  ];
  const shown = all.filter((r) => `${r.name} ${r.description}`.toLowerCase().includes(q));
  const start = (what: "workflow" | "flow") => {
    setKind(what);
    setError("");
    setNaming("");
  };
  return (
    <>
      <div className="fl-scrim" onClick={onClose} />
      <div
        className="fl-chooser"
        role="dialog"
        aria-label="Open a workflow or a flow"
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }}
      >
        {naming === null ? (
          <span className="fl-pick-new">
            <button type="button" className="fl-new" onClick={() => start("workflow")}>New workflow</button>
            <button type="button" className="fl-new" onClick={() => start("flow")}>New flow</button>
          </span>
        ) : (
          <form className="row" aria-label={`New ${kind}`} onSubmit={(e) => { e.preventDefault(); create(naming.trim()); }}>
            <input autoFocus aria-label={`Name of the new ${kind}`} placeholder={`my-${kind}`} value={naming} onChange={(e) => setNaming(e.target.value)} />
            <button type="submit" className="primary">Create</button>
          </form>
        )}
        {error && <p className="sb-error" role="alert" data-error="new">{error}</p>}
        <input ref={input} type="search" placeholder="Filter workflows and flows" aria-label="Filter workflows and flows" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <ul>
          {shown.map((r) => (
            <li key={r.name}>
              <button type="button" data-pick={r.name} onClick={() => onPick(r.name)}>
                <span className="fl-pick-name">{r.name}</span>
                <span className="fl-pick-kind">{r.kind}</span>
                <span className="fl-pick-about">{r.description}</span>
              </button>
            </li>
          ))}
        </ul>
        {shown.length === 0 && <p className="fl-none">Nothing matches.</p>}
      </div>
    </>
  );
}
