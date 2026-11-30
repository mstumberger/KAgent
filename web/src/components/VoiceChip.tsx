// The voice chip (it was in the title bar until 2026-11-30, now in the sidebar's status row: shell.md section 10.2):
// voice keeps running across views, so it shows everywhere, with mute and end. In the rail: three icon buttons.
import Icon from "./Icon";
import { setView } from "../store";
import { useVoice } from "../voice/useVoice";

export default function VoiceChip({ rail = false }: { rail?: boolean }) {
  const v = useVoice();
  if (!v.active) return null;
  const status = v.muted ? "mic muted" : v.status === "live" ? "listening" : v.status;
  if (rail) {
    return (
      <span className={`voice-chip rail st-${v.status}${v.muted ? " muted" : ""}`}>
        <button className="sb-icon-btn" onClick={() => setView("voice")} title={`Voice session: ${status}`} aria-label={`Voice session: ${status}`}>
          <Icon name="mic" size={15} />
        </button>
        <button className="sb-icon-btn" onClick={() => v.setMuted(!v.muted)} title={v.muted ? "Unmute" : "Mute"} aria-label={v.muted ? "unmute" : "mute"}>
          <Icon name={v.muted ? "mic" : "micOff"} size={15} />
        </button>
        <button className="sb-icon-btn danger" onClick={() => v.stop()} title="End the voice session" aria-label="end">
          <Icon name="close" size={15} />
        </button>
      </span>
    );
  }
  return (
    <span className={`voice-chip st-${v.status}${v.muted ? " muted" : ""}`}>
      <button className="tab" onClick={() => setView("voice")} title="voice session">
        {status}
      </button>
      <button className="tab" onClick={() => v.setMuted(!v.muted)}>{v.muted ? "unmute" : "mute"}</button>
      <button className="tab danger" onClick={() => v.stop()}>end</button>
    </span>
  );
}
