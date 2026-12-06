// The handle on the edge of a pane (sidebar.md "Resizable panes"; the pattern and the numbers are ZCode's
// `app-shell/WorkspaceShellLayout.tsx`): the width lives in a CSS variable on the page, so a drag changes the layout
// without a render of React, and it is kept in this browser under one key.
import { useEffect, useRef, type KeyboardEvent, type PointerEvent } from "react";
import "./panes.css";

export const PANES_KEY = "kagent.panes";
/** A pane never takes more than this part of the window. */
export const MAX_RATIO = 0.5;
/** One press of an arrow key. */
export const KEY_STEP = 16;

/** The width a pane may have in a window `total` px wide: at least `min`, at most half the window. */
export function clampWidth(width: number, min: number, total: number): number {
  const max = Math.max(min, Math.floor(total * MAX_RATIO));
  return Math.round(Math.max(min, Math.min(width, max)));
}

function stored(): Record<string, number> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(PANES_KEY) ?? "{}");
    return v && typeof v === "object" ? (v as Record<string, number>) : {};
  } catch {
    return {};
  }
}

function store(name: string, width: number | null) {
  try {
    const all = stored();
    if (width === null) delete all[name];
    else all[name] = width;
    localStorage.setItem(PANES_KEY, JSON.stringify(all));
  } catch {
    // A private window: the width lasts for this page only.
  }
}

type Props = {
  /** The name the width is kept under. */
  name: string;
  /** The CSS variable the pane's rules read. */
  cssVar: string;
  def: number;
  min: number;
  /** Where the handle stands on its pane: `right` grows the pane to the right (the side menu), `left` to the left. */
  edge: "right" | "left";
  label: string;
};

export default function PaneHandle({ name, cssVar, def, min, edge, label }: Props) {
  const width = useRef(def);
  const drag = useRef<{ x: number; w: number } | null>(null);
  const put = (w: number) => {
    width.current = clampWidth(w, min, window.innerWidth);
    document.documentElement.style.setProperty(cssVar, `${width.current}px`);
  };
  useEffect(() => {
    const kept = Number(stored()[name]);
    put(Number.isFinite(kept) && kept > 0 ? kept : def);
    const onResize = () => {
      put(width.current);
    };
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
    };
    // The props of a handle never change while it is mounted.
  }, []);
  const sign = edge === "right" ? 1 : -1;
  const down = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // A pointer the browser does not know (a test's): the drag still follows the moves over the handle.
    }
    drag.current = { x: e.clientX, w: width.current };
    document.documentElement.dataset.paneResizing = name;
  };
  const move = (e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    put(drag.current.w + sign * (e.clientX - drag.current.x));
  };
  const up = (e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    drag.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    delete document.documentElement.dataset.paneResizing;
    store(name, width.current);
  };
  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    put(width.current + sign * (e.key === "ArrowRight" ? KEY_STEP : -KEY_STEP));
    store(name, width.current);
  };
  const reset = () => {
    put(def);
    store(name, null);
  };
  return (
    <div
      className={`pane-handle ${edge} for-${name}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      title={`${label}: drag, or the arrow keys; double click for the usual width`}
      tabIndex={0}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onKeyDown={key}
      onDoubleClick={reset}
    />
  );
}
