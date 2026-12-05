// The close button of the main window (ui-settings.md section 22, shell.md section 10.2): the window has the system frame, but the owner also wants a
// button in the page. It is the daemon's own path, the call "Hide to tray" makes: the window goes away (its browser ends at once with the default
// settings, footprint.md section 8.1) and KAgent keeps running in the tray. Drawn in KAgent's own window only (`?app`); a browser tab has none.
import Icon from "./Icon";
import "./winbar.css";

export default function WinBar({ close }: { close?: () => void }) {
  if (!close) return null;
  return (
    <div className="winbar">
      <button type="button" className="winbar-close" aria-label="Close window" title="Close the window; KAgent keeps running in the tray" onClick={close}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
