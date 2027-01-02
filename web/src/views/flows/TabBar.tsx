// The tabs (flow-canvas.md section 2): the Map first and fixed, then a tab for each open workflow, then "+". Tabs after the Map are
// reordered by dragging; Arrow Left and Right move between them.
import { useRef, type DragEvent, type KeyboardEvent } from "react";
import Icon from "../../components/Icon";

interface Props {
  open: string[];
  active: string;
  running: ReadonlySet<string>;
  /** Tabs that are graph flows: they say so. */
  flows: ReadonlySet<string>;
  /** Tabs with changes that are not saved. */
  dirty: ReadonlySet<string>;
  onPick: (name: string) => void;
  onClose: (name: string) => void;
  onMove: (name: string, onto: string) => void;
  onAdd: () => void;
}

export default function TabBar({ open, active, running, flows, dirty, onPick, onClose, onMove, onAdd }: Props) {
  const dragged = useRef("");
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
    const all = ["", ...open];
    const next = all[(all.indexOf(active) + (e.key === "ArrowRight" ? 1 : all.length - 1)) % all.length];
    onPick(next);
    requestAnimationFrame(() => document.querySelector<HTMLElement>(`.fl-tabs [role="tab"][data-tab="${next}"]`)?.focus());
  };
  const over = (e: DragEvent) => {
    if (dragged.current) e.preventDefault();
  };
  const tab = (name: string) => (
    <button type="button" role="tab" data-tab={name} aria-selected={name === active} aria-controls="fl-panel" tabIndex={name === active ? 0 : -1} onClick={() => onPick(name)}>
      {running.has(name) && (
        <>
          <span className="fl-running" aria-hidden="true" />
          <span className="fl-sr">running </span>
        </>
      )}
      {name || "Map"}
      {flows.has(name) && <span className="fl-tag">flow</span>}
      {dirty.has(name) && (
        <>
          <span className="fl-dirty" aria-hidden="true" />
          <span className="fl-sr"> unsaved</span>
        </>
      )}
    </button>
  );
  return (
    <div className="fl-bar">
      <div className="fl-tabs" role="tablist" aria-label="Flows" onKeyDown={keys}>
        <span className="fl-tabwrap" data-active={active === ""}>{tab("")}</span>
        {open.map((name) => (
          <span
            key={name}
            className="fl-tabwrap"
            data-active={name === active}
            data-name={name}
            draggable
            onDragStart={(e) => {
              dragged.current = name;
              e.dataTransfer.setData("text/plain", name);
              e.dataTransfer.effectAllowed = "move";
            }}
            onDragOver={over}
            onDrop={(e) => {
              e.preventDefault();
              if (dragged.current) onMove(dragged.current, name);
              dragged.current = "";
            }}
            onDragEnd={() => {
              dragged.current = "";
            }}
          >
            {tab(name)}
            <button type="button" className="fl-tabx" aria-label={`Close ${name}`} onClick={() => onClose(name)}>
              <Icon name="close" size={11} />
            </button>
          </span>
        ))}
      </div>
      <button type="button" className="fl-add" aria-label="Open a workflow or a flow" title="Open a workflow or a flow" onClick={onAdd}>
        <Icon name="plus" size={14} />
      </button>
    </div>
  );
}
