// The chooser behind "+" (flow-canvas.md section 2): the workflows, shipped first, with a filter.
import { useEffect, useRef, useState } from "react";
import { useOverlay } from "../../router/overlays";
import { NAME_RULE, type Row } from "../../settings/workflows/api";

interface Props {
  rows: Row[];
  onPick: (name: string) => void;
  onClose: () => void;
  /** Make an empty own workflow of this name and open it. */
  onNew: (name: string) => Promise<void>;
}

export default function Chooser({ rows, onPick, onClose, onNew }: Props) {
  const [filter, setFilter] = useState("");
  const [naming, setNaming] = useState<string | null>(null);
  const [error, setError] = useState("");
  const create = (name: string) => {
    if (!NAME_RULE.test(name)) return setError("Lower case letters, digits and hyphens, at most 64, starting with a letter or a digit.");
    setError("");
    onNew(name).catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };
  const input = useRef<HTMLInputElement>(null);
  useOverlay(true, onClose);
  useEffect(() => {
    input.current?.focus();
  }, []);
  const q = filter.trim().toLowerCase();
  const shown = [...rows].sort((a, b) => Number(b.shipped) - Number(a.shipped) || a.name.localeCompare(b.name)).filter((r) => `${r.name} ${r.description}`.toLowerCase().includes(q));
  return (
    <>
      <div className="fl-scrim" onClick={onClose} />
      <div
        className="fl-chooser"
        role="dialog"
        aria-label="Open a workflow"
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }}
      >
        {naming === null ? (
          <button type="button" className="fl-new" onClick={() => setNaming("")}>New workflow</button>
        ) : (
          <form className="row" aria-label="New workflow" onSubmit={(e) => { e.preventDefault(); create(naming.trim()); }}>
            <input autoFocus aria-label="Name of the new workflow" placeholder="my-workflow" value={naming} onChange={(e) => setNaming(e.target.value)} />
            <button type="submit" className="primary">Create</button>
          </form>
        )}
        {error && <p className="sb-error" role="alert" data-error="new">{error}</p>}
        <input ref={input} type="search" placeholder="Filter workflows" aria-label="Filter workflows" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <ul>
          {shown.map((r) => (
            <li key={r.name}>
              <button type="button" data-pick={r.name} onClick={() => onPick(r.name)}>
                <span className="fl-pick-name">{r.name}</span>
                <span className="fl-pick-kind">{r.shipped ? "Shipped" : "Yours"}</span>
                <span className="fl-pick-about">{r.description}</span>
              </button>
            </li>
          ))}
        </ul>
        {shown.length === 0 && <p className="fl-none">No workflow matches.</p>}
      </div>
    </>
  );
}
