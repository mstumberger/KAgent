// The top of the sidebar (shell.md section 10.2): the controls of the title bar that was removed when the main
// window got the system frame. The bar: the sidebar toggle, Back and Forward, and in KAgent's own window Shrink to
// widget and Hide to tray. The status row under it: Stop all, the screen watch, the time tracker and the voice chip,
// while they have something to show. In the rail both are a column of icon buttons.
import { api } from "../../api";
import { useStore } from "../../store";
import Icon from "../Icon";
import NavButtons from "../../router/NavButtons";
import TrackerChip from "../TrackerChip";
import VoiceChip from "../VoiceChip";
import WatchChip from "../WatchChip";
import { toggleSidebar } from "./store";
import { useNarrow } from "./useNarrow";
import "../sidebar-bar.css";

/** What the window buttons do: the app window only (a browser tab has none). */
export interface WindowActions {
  shrink: () => void;
  hide: () => void;
}

export default function SidebarBar({ rail, win }: { rail: boolean; win?: WindowActions }) {
  const s = useStore();
  const narrow = useNarrow();
  const running = (s.state?.running?.length ?? 0) > 0;
  return (
    <>
      <div className={`sb-bar${rail ? " rail" : ""}`}>
        <button
          id="sidebar-toggle"
          type="button"
          className="sb-icon-btn"
          title="Toggle the sidebar"
          aria-label="Toggle the sidebar"
          aria-expanded={narrow ? s.sidebarDrawer : !s.sidebarCollapsed}
          aria-controls={narrow ? "sidebar-drawer" : "sidebar"}
          onClick={toggleSidebar}
        >
          <Icon name="sidebar" size={15} />
        </button>
        <NavButtons />
        {win && (
          <div className="sb-win" role="group" aria-label="Window">
            <button type="button" className="sb-icon-btn" title="Shrink to the small always-on-top widget" aria-label="Shrink to widget" onClick={win.shrink}>
              <Icon name="shrink" size={15} />
            </button>
            <button type="button" className="sb-icon-btn" title="Hide to the tray (keeps listening)" aria-label="Hide to tray" onClick={win.hide}>
              <Icon name="tray" size={15} />
            </button>
          </div>
        )}
      </div>
      <div className={`sb-status${rail ? " rail" : ""}`} role="group" aria-label="Status">
        {running &&
          (rail ? (
            <button type="button" className="sb-icon-btn danger sb-stop" title="Kill switch: cancel every running turn and tool" aria-label="Stop all" onClick={() => void api.post("/api/stop-all", {})}>
              <Icon name="stop" size={15} />
            </button>
          ) : (
            <button type="button" className="tab danger sb-stop" title="Kill switch: cancel every running turn and tool" onClick={() => void api.post("/api/stop-all", {})}>
              Stop all
            </button>
          ))}
        <WatchChip compact={rail} />
        <TrackerChip compact={rail} />
        <VoiceChip rail={rail} />
      </div>
    </>
  );
}
