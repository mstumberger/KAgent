// The main window's buttons (shell.md sections 10.9, 10.12, 10.13): the window has no system frame, so the page draws them in KAgent's own window
// only (`?app`; a browser tab and the widget have none). ONE group (`.winbtns`) at the window's top right: Shrink to widget, Minimize (Tauri host
// only), Maximize or Restore, Close window. It is the last item of the side pane's header while that pane is open beside the view (SidePane.tsx),
// otherwise the strip `.winbar` at the top of the view holds it. Close is the call "Hide to tray" made: the window goes away and KAgent keeps
// running in the tray. The empty part of the strip and of the pane's header drags the window and a double click maximizes it (frame.ts).
import { createContext, useContext } from "react";
import Icon from "./Icon";
import { startDrag } from "../frame";
import { isTauriHost } from "../host";
import "./winbar.css";

export interface WindowControls {
  shrink: () => void;
  close: () => void;
  maximized: boolean;
  toggleMax: () => void;
  minimize?: () => void;
}

/** Set by App in KAgent's own window; null in a tab and in the widget. */
export const WindowControlsContext = createContext<WindowControls | null>(null);

/** Drag and double click for a header that holds the group (the strip, the side pane's header). */
export function useWindowDrag(): Record<string, unknown> {
  const w = useContext(WindowControlsContext);
  if (!w) return {};
  return {
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => startDrag(e, w.toggleMax),
    onDoubleClick: (e: React.MouseEvent) => {
      if (!isTauriHost() && !(e.target as Element).closest("button")) w.toggleMax();
    },
  };
}

export function WindowButtons() {
  const w = useContext(WindowControlsContext);
  if (!w) return null;
  const max = w.maximized ? { label: "Restore", title: "Restore the window", icon: "restore" } : { label: "Maximize", title: "Maximize the window", icon: "max" };
  return (
    <div className="winbtns" role="group" aria-label="Window">
      <button type="button" className="winbar-btn winbar-shrink" aria-label="Shrink to widget" title="Shrink to the small always-on-top widget" onClick={w.shrink}>
        <Icon name="shrink" size={16} />
      </button>
      {w.minimize && (
        <button type="button" className="winbar-btn winbar-min" aria-label="Minimize" title="Minimize the window" onClick={w.minimize}>
          <Icon name="min" size={16} />
        </button>
      )}
      <button type="button" className="winbar-btn winbar-max" aria-label={max.label} title={max.title} onClick={w.toggleMax}>
        <Icon name={max.icon} size={16} />
      </button>
      <button type="button" className="winbar-btn winbar-close" aria-label="Close window" title="Close the window; KAgent keeps running in the tray" onClick={w.close}>
        <Icon name="close" size={16} />
      </button>
    </div>
  );
}

/** The strip at the top of the view; it holds the group unless the side pane's header does. */
export default function WinBar() {
  const w = useContext(WindowControlsContext);
  const drag = useWindowDrag();
  if (!w) return null;
  return (
    <div className="winbar" {...drag}>
      <WindowButtons />
    </div>
  );
}
