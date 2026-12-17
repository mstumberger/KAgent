// The card "Window" of Desktop and apps (shell.md section 10.14): which program shows KAgent's window, Brave (as today) or KAgent's own
// window (`kagent-window`). The daemon says whether the program is installed and how to build it; a change applies at the next
// opening, or at once with "Switch now". The key is a protected setting: the agent cannot change it.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { GroupCard, Row } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { useStore } from "../../store";
import Select from "../Select";

interface HostStatus {
  setting: "browser" | "tauri";
  installed: boolean;
  using: "browser" | "tauri" | "none";
  fellBack: boolean;
  build: string;
  notKnown: string;
}

export default function WindowCard() {
  const settings = useStore().state?.settings;
  const chosen = settings?.footprint?.windowHost ?? "browser";
  const { save } = useSettingPatch();
  const [status, setStatus] = useState<HostStatus | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    void api
      .get<HostStatus>("/api/ui/window-host")
      .then((s) => live && setStatus(s))
      .catch(() => live && setStatus(null));
    return () => {
      live = false;
    };
  }, [chosen]);

  const switchNow = async () => {
    setBusy(true);
    setNote("");
    try {
      const r = await api.post<{ reopened: boolean; status: HostStatus }>("/api/ui/window-host/apply");
      setStatus(r.status);
      setNote(r.reopened ? "The window opened again with the new choice." : "No window was open: the choice applies the next time it opens.");
    } catch (e) {
      setNote(`Could not switch: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <GroupCard title="Window" description="The program that shows KAgent's own window (the widget and the main window). Your conversation stays: it lives in KAgent, and the window picks it up again.">
      <Row label="Window" hint="Applies the next time the window opens, or at once with the button below.">
        <Select aria-label="Window host" value={chosen} disabled={!settings} onChange={(e) => void save("footprint", { windowHost: e.target.value })}>
          <option value="browser">Brave (as today)</option>
          <option value="tauri">KAgent&apos;s own window</option>
        </Select>
      </Row>
      {status && !status.installed && (
        <p className="hint" role="note" data-testid="window-not-installed">
          KAgent&apos;s own window is not installed on this machine, so the Brave window opens whatever you choose. To build and install it (it needs the GTK and WebKitGTK development packages), run in the KAgent folder:{" "}
          <code>{status.build}</code>
        </p>
      )}
      {status?.fellBack && (
        <p className="ui-inline-bad" role="alert" data-testid="window-fell-back">
          KAgent&apos;s own window stopped twice at its start, so the Brave window opens instead. Your choice is kept; press Switch now to try it again.
        </p>
      )}
      {status && <p className="hint">{status.notKnown}</p>}
      <div className="row">
        <button disabled={busy || !status} onClick={() => void switchNow()}>
          Switch now
        </button>
        {note && (
          <span className="hint" role="status">
            {note}
          </span>
        )}
      </div>
    </GroupCard>
  );
}
