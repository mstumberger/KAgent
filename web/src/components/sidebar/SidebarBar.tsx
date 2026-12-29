// The top of the sidebar (shell.md section 10.2): the controls of the title bar that was removed when the main
// window got the system frame. The bar: the sidebar toggle, Back and Forward, and in KAgent's own window Shrink to
// widget and Hide to tray. The status row under it: the screen watch, the time tracker and the voice chip,
// while they have something to show. In the rail both are a column of icon buttons. Stop all stands at the end of the bar
// where the sidebar draws no logo line.
import type { ReactNode } from "react";
import { useStore } from "../../store";
import Icon from "../Icon";
import NavButtons from "../../router/NavButtons";
import TrackerChip from "../TrackerChip";
import VoiceChip from "../VoiceChip";
import WatchChip from "../WatchChip";
import { toggleSidebar } from "./store";
import { useNarrow } from "./useNarrow";
import "../sidebar-bar.css";

export default function SidebarBar({ rail, stop }: { rail: boolean; stop?: ReactNode }) {
  const s = useStore();
  const narrow = useNarrow();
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
        {stop}
      </div>
      <div className={`sb-status${rail ? " rail" : ""}`} role="group" aria-label="Status">
        <WatchChip compact={rail} />
        <TrackerChip compact={rail} />
        <VoiceChip rail={rail} />
      </div>
    </>
  );
}
