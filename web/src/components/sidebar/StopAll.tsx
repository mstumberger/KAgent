// The kill switch of the sidebar (shell.md section 10.2). Sidebar.tsx draws it while something runs, in one place only: the
// logo's line, the top bar where there is no logo, or the rail. It takes no room that moves anything (sidebar-bar.css).
import { api } from "../../api";
import Icon from "../Icon";

/** `rail`: the icon alone. Elsewhere the style sheet picks the words or the icon by the line's width. */
export default function StopAll({ rail }: { rail: boolean }) {
  return (
    <button type="button" className="sb-stop" title="Kill switch: cancel every running turn and tool" aria-label="Stop all" onClick={() => void api.post("/api/stop-all", {})}>
      <Icon name="stop" size={14} />
      {!rail && <span className="sb-stop-word">Stop all</span>}
    </button>
  );
}
