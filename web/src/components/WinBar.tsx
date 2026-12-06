// The main window's own bar (shell.md section 10.9, ui-settings.md section 22): the window has no system frame, so this strip at the top of the page
// moves it (the daemon's in-process drag, POST /api/ui/frame), a double click maximizes or restores it, and it holds Maximize and Close. Close is the
// call "Hide to tray" makes: the window goes away (its browser ends at once with the default settings, footprint.md section 8.1) and KAgent keeps
// running in the tray. Drawn in KAgent's own window only (`?app`); a browser tab has none.
import Icon from "./Icon";
import { startDrag } from "../frame";
import "./winbar.css";

export default function WinBar({ close, maximized, toggleMax }: { close?: () => void; maximized?: boolean; toggleMax?: () => void }) {
  if (!close) return null;
  const max = maximized ? { label: "Restore", title: "Restore the window", icon: "restore" } : { label: "Maximize", title: "Maximize the window", icon: "max" };
  return (
    <div className="winbar" onPointerDown={startDrag} onDoubleClick={(e) => { if (!(e.target as Element).closest("button")) toggleMax?.(); }}>
      {toggleMax && (
        <button type="button" className="winbar-btn winbar-max" aria-label={max.label} title={max.title} onClick={toggleMax}>
          <Icon name={max.icon} size={14} />
        </button>
      )}
      <button type="button" className="winbar-btn winbar-close" aria-label="Close window" title="Close the window; KAgent keeps running in the tray" onClick={close}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
