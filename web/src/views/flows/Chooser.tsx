// The chooser behind "+" (flow-canvas.md section 2): the workflows, shipped first, with a filter.
import { useEffect, useRef, useState } from "react";
import { useOverlay } from "../../router/overlays";
import type { Row } from "../../settings/workflows/api";

interface Props {
  rows: Row[];
  onPick: (name: string) => void;
  onClose: () => void;
}

export default function Chooser({ rows, onPick, onClose }: Props) {
  const [filter, setFilter] = useState("");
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
