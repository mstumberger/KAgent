// What stands around the canvas in `edit` mode (flow-canvas.md section 9): the buttons, the palette and the list a wire is aimed with
// from the keyboard. Each is shown only for what the caller can do.
import { useEffect, useRef, type KeyboardEvent } from "react";

export const PALETTE_TYPE = "application/x-kagent-palette";

export interface PaletteItem {
  id: string;
  label: string;
  hint?: string;
  /** Why it cannot be used now. */
  why?: string;
}

export function Palette({ items, onAdd }: { items: PaletteItem[]; onAdd: (id: string) => void }) {
  return (
    <aside className="fl-palette" aria-label="Things to add">
      <h4>Add</h4>
      {items.length === 0 && <p className="hint">Nothing left to add.</p>}
      <ul>
        {items.map((i) => (
          <li key={i.id}>
            <button
              type="button"
              data-add={i.id}
              draggable={!i.why}
              disabled={!!i.why}
              title={i.why ?? i.hint}
              onClick={() => onAdd(i.id)}
              onDragStart={(e) => {
                e.dataTransfer.setData(PALETTE_TYPE, i.id);
                e.dataTransfer.effectAllowed = "copy";
              }}
            >
              {i.label}
            </button>
          </li>
        ))}
      </ul>
    </aside>
  );
}

export interface Tools {
  undo?: () => void;
  redo?: () => void;
  canUndo?: boolean;
  canRedo?: boolean;
  onTidy?: () => void;
  /** Absent: no wires are drawn on this canvas. */
  onWire?: () => void;
  onRemove?: () => void;
  canWire: boolean;
  canRemove: boolean;
}

export function Toolbar(p: Tools) {
  return (
    <div className="fl-tools" role="toolbar" aria-label="Canvas">
      {p.undo && (
        <button type="button" data-tool="undo" disabled={!p.canUndo} title="Undo (Ctrl+Z)" onClick={p.undo}>
          Undo
        </button>
      )}
      {p.redo && (
        <button type="button" data-tool="redo" disabled={!p.canRedo} title="Redo (Ctrl+Shift+Z)" onClick={p.redo}>
          Redo
        </button>
      )}
      {p.onTidy && (
        <button type="button" data-tool="tidy" title="Place every box where the layout puts it" onClick={p.onTidy}>
          Tidy
        </button>
      )}
      {p.onWire && (
        <button type="button" data-tool="wire" disabled={!p.canWire} title="Draw a wire from the selected box (w)" onClick={p.onWire}>
          Wire
        </button>
      )}
      {p.onRemove && (
        <button type="button" data-tool="delete" disabled={!p.canRemove} title="Delete the selection (Delete)" onClick={p.onRemove}>
          Delete
        </button>
      )}
    </div>
  );
}

interface PickerProps {
  from: string;
  targets: { id: string; name: string }[];
  onPick: (id: string) => void;
  onClose: () => void;
}

export function WirePicker({ from, targets, onPick, onClose }: PickerProps) {
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    list.current?.querySelector("button")?.focus();
  }, []);
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const all = [...(list.current?.querySelectorAll("button") ?? [])];
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    all[(at + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
  };
  return (
    <div className="fl-wirepick" role="dialog" aria-label={`Wire from ${from} to`} onKeyDown={keys}>
      <h4>Wire from {from} to</h4>
      <ul ref={list}>
        {targets.map((t) => (
          <li key={t.id}>
            <button type="button" data-target={t.id} onClick={() => onPick(t.id)}>
              {t.name}
            </button>
          </li>
        ))}
      </ul>
      <button type="button" onClick={onClose}>
        Cancel
      </button>
    </div>
  );
}
